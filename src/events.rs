//! Gateway events the bot reacts to (besides commands, which poise handles).

use poise::serenity_prelude::{self as serenity, FullEvent, Mentionable};

use crate::bot::{Data, Error, UNKNOWN_ROLE, discord_error_code};
use crate::db::settings;
use crate::i18n::{self, t};
use crate::{audit, guild_log, voice_rooms};

/// Called by poise for every gateway event. Errors are only written to the log file.
pub async fn handle(
    framework: poise::FrameworkContext<'_, Data, Error>,
    event: &FullEvent,
) -> Result<(), Error> {
    match event {
        FullEvent::GuildMemberAddition { new_member } => {
            audit::member_joined(framework.serenity_context, framework.user_data, new_member).await;
            auto_role(framework, new_member).await
        }
        FullEvent::GuildMemberRemoval { guild_id, user, .. } => {
            audit::member_left(
                framework.serenity_context,
                framework.user_data,
                *guild_id,
                user,
            )
            .await;
            Ok(())
        }
        FullEvent::VoiceStateUpdate { old, new } => {
            let ctx = framework.serenity_context;
            audit::voice(ctx, framework.user_data, old.as_ref(), new).await;
            framework.user_data.music.voice_state_update(new).await;
            voice_rooms::voice_state_update(ctx, framework.user_data, old.as_ref(), new).await
        }
        FullEvent::GuildCreate { guild, .. } => {
            let ctx = framework.serenity_context;
            if let Err(err) = framework.user_data.music.guild_available(guild).await {
                tracing::warn!(guild = %guild.id, "cannot resume music: {err:#}");
            }
            voice_rooms::guild_available(ctx, framework.user_data, guild).await
        }
        FullEvent::Message { new_message } => {
            let ctx = framework.serenity_context;
            audit::message_created(framework.user_data, new_message);
            crate::ai::chat::message(ctx, framework.user_data, new_message).await
        }
        FullEvent::MessageDelete {
            channel_id,
            deleted_message_id,
            guild_id,
        } => {
            let (ctx, data) = (framework.serenity_context, framework.user_data);
            audit::message_deleted(ctx, data, *channel_id, *deleted_message_id, *guild_id).await;
            Ok(())
        }
        FullEvent::MessageUpdate { event, .. } => {
            audit::message_edited(framework.serenity_context, framework.user_data, event).await;
            Ok(())
        }
        FullEvent::GuildRoleCreate { new } => {
            audit::role_created(framework.serenity_context, framework.user_data, new).await;
            Ok(())
        }
        FullEvent::GuildRoleUpdate {
            old_data_if_available,
            new,
        } => {
            let (ctx, data) = (framework.serenity_context, framework.user_data);
            audit::role_updated(ctx, data, old_data_if_available.as_ref(), new).await;
            Ok(())
        }
        FullEvent::GuildRoleDelete {
            guild_id,
            removed_role_id,
            removed_role_data_if_available,
        } => {
            let (ctx, data) = (framework.serenity_context, framework.user_data);
            let old = removed_role_data_if_available.as_ref();
            audit::role_deleted(ctx, data, *guild_id, *removed_role_id, old).await;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Gives a new member the guild's auto-role. Failures go to the guild's log channel,
/// a deleted role is also unset.
async fn auto_role(
    framework: poise::FrameworkContext<'_, Data, Error>,
    member: &serenity::Member,
) -> Result<(), Error> {
    let pool = &framework.user_data.pool;
    let guild_id = member.guild_id;
    let Some(role_id) = settings::get(pool, guild_id.get() as i64)
        .await?
        .auto_role_id
    else {
        return Ok(());
    };
    let role_id = serenity::RoleId::new(role_id as u64);
    if member.roles.contains(&role_id) {
        return Ok(());
    }
    let http = &framework.serenity_context.http;
    let Err(err) = http
        .add_member_role(guild_id, member.user.id, role_id, Some("Auto-role"))
        .await
    else {
        return Ok(());
    };
    tracing::warn!(%guild_id, user = %member.user.id, role = %role_id, "cannot add auto-role: {err}");
    let lang = i18n::guild_lang(pool, &framework.serenity_context.cache, guild_id).await;
    let text = if discord_error_code(&err) == Some(UNKNOWN_ROLE) {
        settings::clear_auto_role(pool, guild_id.get() as i64).await?;
        t!(lang, "autorole.gone")
    } else {
        t!(
            lang,
            "autorole.failed",
            role = role_id.mention(),
            member = member.mention(),
            error = err
        )
    };
    guild_log::send_to(http.clone(), pool.clone(), guild_id, text);
    Ok(())
}
