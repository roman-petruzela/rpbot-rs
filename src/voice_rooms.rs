//! Temporary voice rooms: joining the guild's trigger channel creates a room for the member,
//! the bot deletes it once it is empty.
//!
//! Rooms are stored in the database (`db::voice_rooms`), so empty rooms left behind by a
//! restart or a crash are deleted when the guild becomes available again.

use anyhow::Context as _;
use poise::serenity_prelude::{self as serenity, Mentionable};
use serenity::{
    ChannelId, ChannelType, CreateChannel, GuildId, Member, PermissionOverwrite,
    PermissionOverwriteType, Permissions, UserId, VoiceState,
};

use crate::bot::{Data, Error, UNKNOWN_CHANNEL, discord_error_code};
use crate::db::{settings, voice_rooms};
use crate::guild_log;
use crate::i18n::{self, Lang, t};

/// Discord's channel name length limit in characters.
const MAX_NAME_CHARS: usize = 100;

/// A member joined, left or switched a voice channel.
pub async fn voice_state_update(
    ctx: &serenity::Context,
    data: &Data,
    old: Option<&VoiceState>,
    new: &VoiceState,
) -> Result<(), Error> {
    let Some(guild_id) = new.guild_id else {
        return Ok(());
    };
    let before = old.and_then(|state| state.channel_id);
    // Mute, deafen, stream etc. keep the channel; ignore them before touching the database.
    if before == new.channel_id {
        return Ok(());
    }
    if let Some(channel) = before {
        let empty = ctx
            .cache
            .guild(guild_id)
            .is_some_and(|guild| !occupied(guild.voice_states.values(), channel));
        if empty {
            delete_if_temporary(ctx, data, guild_id, channel).await?;
        }
    }

    let (Some(channel), Some(member)) = (new.channel_id, new.member.as_ref()) else {
        return Ok(());
    };
    if member.user.bot {
        return Ok(());
    }
    let settings = settings::get(&data.pool, guild_id.get() as i64).await?;
    if settings.voice_trigger_channel_id != Some(channel.get() as i64) {
        return Ok(());
    }
    let template = settings.voice_name_template.as_deref();
    create_room(ctx, data, guild_id, channel, template, member, &[]).await
}

/// The guild became available (start-up, reconnect, bot added): deletes rooms that emptied
/// while the bot was offline and gives members waiting in the trigger channel a room.
pub async fn guild_available(
    ctx: &serenity::Context,
    data: &Data,
    guild: &serenity::Guild,
) -> Result<(), Error> {
    let pool = &data.pool;
    for id in voice_rooms::list(pool, guild.id.get() as i64).await? {
        let channel = ChannelId::new(id as u64);
        if !guild.channels.contains_key(&channel) {
            // Deleted by hand while the bot was offline.
            voice_rooms::remove(pool, id).await?;
        } else if !occupied(guild.voice_states.values(), channel) {
            delete_if_temporary(ctx, data, guild.id, channel).await?;
        }
    }

    let settings = settings::get(pool, guild.id.get() as i64).await?;
    let Some(trigger) = settings.voice_trigger_channel_id else {
        return Ok(());
    };
    let trigger = ChannelId::new(trigger as u64);
    let waiting: Vec<&Member> = guild
        .voice_states
        .values()
        .filter(|state| state.channel_id == Some(trigger))
        .filter_map(|state| {
            state
                .member
                .as_ref()
                .or_else(|| guild.members.get(&state.user_id))
        })
        .filter(|member| !member.user.bot)
        .collect();
    // One room for everyone who waited, owned by the first of them.
    let Some((owner, others)) = waiting.split_first() else {
        return Ok(());
    };
    let others: Vec<UserId> = others.iter().map(|member| member.user.id).collect();
    let template = settings.voice_name_template.as_deref();
    create_room(ctx, data, guild.id, trigger, template, owner, &others).await
}

/// Whether anybody is connected to `channel`.
fn occupied<'a>(mut states: impl Iterator<Item = &'a VoiceState>, channel: ChannelId) -> bool {
    states.any(|state| state.channel_id == Some(channel))
}

/// Creates a room next to the trigger channel for `owner` and moves `owner` and `others` there.
/// Failures the guild's admins can fix (missing permissions) go to the log channel.
async fn create_room(
    ctx: &serenity::Context,
    data: &Data,
    guild_id: GuildId,
    trigger: ChannelId,
    template: Option<&str>,
    owner: &Member,
    others: &[UserId],
) -> Result<(), Error> {
    // The room starts with the trigger channel's permissions, so a private category stays private.
    let (category, mut overwrites) = {
        let guild = ctx.cache.guild(guild_id).context("guild is not cached")?;
        let trigger = guild
            .channels
            .get(&trigger)
            .context("trigger channel is not cached")?;
        (trigger.parent_id, trigger.permission_overwrites.clone())
    };
    let bot_id = ctx.cache.current_user().id;
    allow(
        &mut overwrites,
        PermissionOverwriteType::Member(bot_id),
        Permissions::VIEW_CHANNEL | Permissions::CONNECT | Permissions::MOVE_MEMBERS,
    );
    // Lets the owner rename the room or set a user limit, like in the Python bot, and come
    // back into it after `/voice lock`.
    allow(
        &mut overwrites,
        PermissionOverwriteType::Member(owner.user.id),
        Permissions::VIEW_CHANNEL | Permissions::CONNECT | Permissions::MANAGE_CHANNELS,
    );
    let lang = i18n::guild_lang(&data.pool, &ctx.cache, guild_id).await;
    let name = room_name(lang, template, owner.display_name());
    let mut builder = CreateChannel::new(name)
        .kind(ChannelType::Voice)
        .permissions(overwrites)
        .audit_log_reason("Temporary voice room");
    if let Some(category) = category {
        builder = builder.category(category);
    }

    let room = match guild_id.create_channel(&ctx.http, builder).await {
        Ok(room) => room,
        Err(err) => {
            tracing::warn!(%guild_id, user = %owner.user.id, "cannot create voice room: {err}");
            let text = t!(
                lang,
                "voiceroom.create_failed",
                user = owner.mention(),
                error = err
            );
            guild_log::send_to(ctx.http.clone(), data.pool.clone(), guild_id, text);
            return Ok(());
        }
    };
    let pool = &data.pool;
    let stored = voice_rooms::add(
        pool,
        guild_id.get() as i64,
        room.id.get() as i64,
        owner.user.id.get() as i64,
    )
    .await;
    if let Err(err) = stored {
        // Unknown to the database, it would never be deleted.
        if let Err(delete_err) = room.id.delete(&ctx.http).await {
            tracing::warn!(%guild_id, room = %room.id, "cannot delete unstored room: {delete_err}");
        }
        return Err(err.into());
    }
    tracing::info!(%guild_id, room = %room.id, owner = %owner.user.id, "voice room created");
    guild_log::send_to(
        ctx.http.clone(),
        pool.clone(),
        guild_id,
        t!(
            lang,
            "voiceroom.created",
            room = room.id.mention(),
            user = owner.mention()
        ),
    );

    let mut moved = 0;
    for user in std::iter::once(owner.user.id).chain(others.iter().copied()) {
        match guild_id.move_member(&ctx.http, user, room.id).await {
            Ok(_) => moved += 1,
            // Usually the member has already left the trigger channel.
            Err(err) => tracing::info!(%guild_id, %user, "cannot move member to room: {err}"),
        }
    }
    if moved == 0 {
        delete_if_temporary(ctx, data, guild_id, room.id).await?;
    }
    Ok(())
}

/// Adds `permissions` to the overwrite for `kind` (creating it) and removes them from its denies.
fn allow(
    overwrites: &mut Vec<PermissionOverwrite>,
    kind: PermissionOverwriteType,
    permissions: Permissions,
) {
    match overwrites
        .iter_mut()
        .find(|overwrite| overwrite.kind == kind)
    {
        Some(overwrite) => {
            overwrite.allow |= permissions;
            overwrite.deny -= permissions;
        }
        None => overwrites.push(PermissionOverwrite {
            allow: permissions,
            deny: Permissions::empty(),
            kind,
        }),
    }
}

/// Deletes `channel` if it is a temporary room. A room that cannot be deleted stays stored
/// and is tried again when it empties next time or after a restart.
async fn delete_if_temporary(
    ctx: &serenity::Context,
    data: &Data,
    guild_id: GuildId,
    channel: ChannelId,
) -> Result<(), Error> {
    let pool = &data.pool;
    if voice_rooms::owner(pool, channel.get() as i64)
        .await?
        .is_none()
    {
        return Ok(());
    }
    let lang = i18n::guild_lang(pool, &ctx.cache, guild_id).await;
    match channel.delete(&ctx.http).await {
        Ok(deleted) => {
            tracing::info!(%guild_id, room = %channel, "empty voice room deleted");
            let name = deleted.guild().map(|room| room.name).unwrap_or_default();
            guild_log::send_to(
                ctx.http.clone(),
                pool.clone(),
                guild_id,
                t!(lang, "voiceroom.deleted", name = name),
            );
        }
        // Deleted by hand, or by another event handled at the same time.
        Err(err) if discord_error_code(&err) == Some(UNKNOWN_CHANNEL) => {}
        Err(err) => {
            tracing::warn!(%guild_id, room = %channel, "cannot delete voice room: {err}");
            guild_log::send_to(
                ctx.http.clone(),
                pool.clone(),
                guild_id,
                t!(
                    lang,
                    "voiceroom.delete_failed",
                    room = channel.mention(),
                    error = err
                ),
            );
            return Ok(());
        }
    }
    voice_rooms::remove(pool, channel.get() as i64).await?;
    Ok(())
}

/// Room name from the guild's template, cut to Discord's limit.
fn room_name(lang: Lang, template: Option<&str>, member_name: &str) -> String {
    // `{name}` is the member's display name; the default template is a translated text.
    let default = t!(lang, "voicerooms.default_template");
    let name = template.unwrap_or(&default).replace("{name}", member_name);
    let name = name.trim();
    if name.is_empty() {
        return member_name.chars().take(MAX_NAME_CHARS).collect();
    }
    name.chars().take(MAX_NAME_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_names() {
        let cs = Lang::Cs;
        assert_eq!(room_name(cs, None, "Pepa"), "Místnost Pepa");
        assert_eq!(room_name(Lang::En, None, "Pepa"), "Pepa's room");
        assert_eq!(room_name(cs, Some("{name} roomka"), "Pepa"), "Pepa roomka");
        assert_eq!(room_name(cs, Some("Hospoda"), "Pepa"), "Hospoda");
        assert_eq!(room_name(cs, Some("  "), "Pepa"), "Pepa");
        let long = "x".repeat(150);
        assert_eq!(room_name(cs, Some("{name}"), &long).chars().count(), 100);
    }

    #[test]
    fn allow_merges_overwrites() {
        let user = PermissionOverwriteType::Member(UserId::new(1));
        let mut overwrites = vec![PermissionOverwrite {
            allow: Permissions::SPEAK,
            deny: Permissions::CONNECT | Permissions::STREAM,
            kind: user,
        }];
        allow(&mut overwrites, user, Permissions::CONNECT);
        assert_eq!(
            overwrites[0].allow,
            Permissions::SPEAK | Permissions::CONNECT
        );
        assert_eq!(overwrites[0].deny, Permissions::STREAM);

        let other = PermissionOverwriteType::Member(UserId::new(2));
        allow(&mut overwrites, other, Permissions::MANAGE_CHANNELS);
        assert_eq!(overwrites.len(), 2);
    }
}
