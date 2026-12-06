//! Gateway events the bot reacts to (besides commands, which poise handles).

use poise::serenity_prelude::{self as serenity, FullEvent, Mentionable};

use crate::bot::{Data, Error, UNKNOWN_ROLE, discord_error_code};
use crate::db::settings;
use crate::i18n::{self, t};
use crate::{guild_log, voice_rooms};

/// Called by poise for every gateway event. Errors are only written to the log file.
pub async fn handle(
    framework: poise::FrameworkContext<'_, Data, Error>,
    event: &FullEvent,
) -> Result<(), Error> {
    match event {
        FullEvent::GuildMemberAddition { new_member } => auto_role(framework, new_member).await,
        FullEvent::VoiceStateUpdate { old, new } => {
            let ctx = framework.serenity_context;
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
            crate::ai::chat::message(ctx, framework.user_data, new_message).await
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
