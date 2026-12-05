//! Temporary voice rooms: `/voicerooms` (admin settings) and `/voice` (room owners).
//! Creating and deleting the rooms is handled in `voice_rooms`.

use anyhow::Context as _;
use poise::serenity_prelude::{self as serenity, Mentionable};
use serenity::{PermissionOverwrite, PermissionOverwriteType, Permissions};

use crate::bot::{Context, Error};
use crate::db::settings::{self, GuildSettings};
use crate::db::voice_rooms;
use crate::guild_log;

/// Dočasné voice místnosti: vstup do spouštěcího kanálu vytvoří místnost.
// Permissions and guild_only are inherited by the subcommands.
#[poise::command(
    slash_command,
    category = "admin",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    default_member_permissions = "ADMINISTRATOR",
    subcommands("voicerooms_show", "voicerooms_set", "voicerooms_off"),
    subcommand_required
)]
pub async fn voicerooms(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Ukáže nastavení dočasných místností.
#[poise::command(slash_command, rename = "show")]
async fn voicerooms_show(ctx: Context<'_>) -> Result<(), Error> {
    let settings = settings::get(&ctx.data().pool, super::guild_key(ctx)?).await?;
    let content = match settings.voice_trigger_channel_id {
        Some(trigger) => format!(
            "Spouštěcí kanál: {}, název místností: `{}`.",
            serenity::ChannelId::new(trigger as u64).mention(),
            settings
                .voice_name_template
                .as_deref()
                .unwrap_or("výchozí (Místnost {name})")
        ),
        None => "Dočasné místnosti jsou vypnuté.".to_owned(),
    };
    super::reply(ctx, &content).await
}

/// Zapne dočasné místnosti.
#[poise::command(
    slash_command,
    rename = "set",
    required_bot_permissions = "MANAGE_CHANNELS | MOVE_MEMBERS"
)]
async fn voicerooms_set(
    ctx: Context<'_>,
    #[rename = "kanál"]
    #[description = "Spouštěcí voice kanál"]
    #[channel_types("Voice")]
    trigger: serenity::GuildChannel,
    #[rename = "název"]
    #[description = "Název místnosti, {name} = jméno člena (např. „Místnost {name}“)"]
    #[max_length = 100]
    template: Option<String>,
) -> Result<(), Error> {
    let settings = GuildSettings {
        voice_trigger_channel_id: Some(trigger.id.get() as i64),
        voice_name_template: template.filter(|template| !template.trim().is_empty()),
        ..Default::default()
    };
    settings::merge(&ctx.data().pool, super::guild_key(ctx)?, &settings).await?;
    tracing::info!(guild_id = ?ctx.guild_id(), trigger = %trigger.id, "voice rooms set");
    guild_log::send(
        ctx,
        format!(
            "{} zapnul dočasné místnosti, spouštěcí kanál {}.",
            ctx.author().mention(),
            trigger.mention()
        ),
    );
    super::reply(
        ctx,
        &format!(
            "Hotovo. Vstup do {} vytvoří dočasnou místnost.",
            trigger.mention()
        ),
    )
    .await
}

/// Vypne dočasné místnosti (existující se smažou, až se vyprázdní).
#[poise::command(slash_command, rename = "off")]
async fn voicerooms_off(ctx: Context<'_>) -> Result<(), Error> {
    settings::clear_voice_trigger(&ctx.data().pool, super::guild_key(ctx)?).await?;
    tracing::info!(guild_id = ?ctx.guild_id(), "voice rooms unset");
    guild_log::send(
        ctx,
        format!("{} vypnul dočasné místnosti.", ctx.author().mention()),
    );
    super::reply(ctx, "Dočasné místnosti vypnuty.").await
}

/// Správa tvé dočasné voice místnosti.
// `room` exempts it from the channel allowlist: the owner types it in the room's own text chat.
#[poise::command(
    slash_command,
    category = "room",
    guild_only,
    required_bot_permissions = "MANAGE_ROLES",
    subcommands("voice_lock", "voice_deny"),
    subcommand_required
)]
pub async fn voice(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Zamkne nebo odemkne tvou místnost pro ostatní.
#[poise::command(slash_command, rename = "lock")]
async fn voice_lock(ctx: Context<'_>) -> Result<(), Error> {
    let room = match author_room(ctx, None).await? {
        Ok(room) => room,
        Err(problem) => return super::reply(ctx, problem).await,
    };
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let everyone = PermissionOverwriteType::Role(serenity::RoleId::new(guild_id.get()));
    let (overwrite, locked) =
        toggle_deny(&room.permission_overwrites, everyone, Permissions::CONNECT);
    room.create_permission(ctx, overwrite).await?;
    let verb = if locked { "zamkl" } else { "odemkl" };
    ctx.say(format!("{} {verb} tuto místnost.", ctx.author().mention()))
        .await?;
    Ok(())
}

/// Zakáže nebo znovu povolí členovi přístup do tvé místnosti.
#[poise::command(slash_command, rename = "deny")]
async fn voice_deny(
    ctx: Context<'_>,
    #[rename = "člen"]
    #[description = "Člen, kterému zakážeš nebo povolíš přístup"]
    member: serenity::Member,
) -> Result<(), Error> {
    let room = match author_room(ctx, Some(&member)).await? {
        Ok(room) => room,
        Err(problem) => return super::reply(ctx, problem).await,
    };
    let (overwrite, denied) = toggle_deny(
        &room.permission_overwrites,
        PermissionOverwriteType::Member(member.user.id),
        Permissions::CONNECT | Permissions::VIEW_CHANNEL,
    );
    room.create_permission(ctx, overwrite).await?;
    let content = if denied {
        let in_room = ctx.guild().is_some_and(|guild| {
            guild
                .voice_states
                .get(&member.user.id)
                .is_some_and(|state| state.channel_id == Some(room.id))
        });
        if in_room {
            // Otherwise the ban would only apply once they leave.
            member
                .guild_id
                .disconnect_member(ctx, member.user.id)
                .await?;
        }
        format!(
            "{} má zakázaný přístup do této místnosti.",
            member.mention()
        )
    } else {
        format!(
            "{} má znovu povolený přístup do této místnosti.",
            member.mention()
        )
    };
    ctx.say(content).await?;
    Ok(())
}

/// The temporary room the author is connected to and may manage (they own it, or have
/// Manage Channels there). With `target`, also checks the author may deny that member.
/// The inner `Err` is a message for the author.
async fn author_room(
    ctx: Context<'_>,
    target: Option<&serenity::Member>,
) -> Result<Result<serenity::GuildChannel, &'static str>, Error> {
    let author = ctx
        .author_member()
        .await
        .context("no member in a guild command")?;
    let channel_id = {
        let guild = ctx.guild().context("guild is not cached")?;
        guild
            .voice_states
            .get(&author.user.id)
            .and_then(|state| state.channel_id)
    };
    let Some(channel_id) = channel_id else {
        return Ok(Err("Pro použití tohoto příkazu musíš být ve voice kanálu."));
    };
    let Some(owner) = voice_rooms::owner(&ctx.data().pool, channel_id.get() as i64).await? else {
        return Ok(Err("Tento příkaz funguje jen v dočasné místnosti."));
    };

    let guild = ctx.guild().context("guild is not cached")?;
    let room = guild
        .channels
        .get(&channel_id)
        .context("voice channel is not cached")?;
    let is_owner = owner == author.user.id.get() as i64;
    if !is_owner && !guild.user_permissions_in(room, &author).manage_channels() {
        return Ok(Err("Tato místnost není pod tvou správou."));
    }
    if let Some(target) = target {
        if target.user.id == author.user.id {
            return Ok(Err("Sám sobě nemůžeš zakázat přístup."));
        }
        if target.user.id == ctx.cache().current_user().id {
            return Ok(Err("Botovi nemůžeš zakázat přístup."));
        }
        let position = |member: &serenity::Member| {
            guild
                .member_highest_role(member)
                .map_or(0, |role| role.position)
        };
        if position(target) > position(&author) {
            return Ok(Err("Nemůžeš zakázat přístup členovi s vyšší rolí."));
        }
    }
    Ok(Ok(room.clone()))
}

/// Denies `permissions` for `kind`, or lifts the deny when they are already denied.
/// Returns the overwrite to save and whether the permissions are denied now.
fn toggle_deny(
    overwrites: &[PermissionOverwrite],
    kind: PermissionOverwriteType,
    permissions: Permissions,
) -> (PermissionOverwrite, bool) {
    let mut overwrite = overwrites
        .iter()
        .find(|overwrite| overwrite.kind == kind)
        .cloned()
        .unwrap_or(PermissionOverwrite {
            allow: Permissions::empty(),
            deny: Permissions::empty(),
            kind,
        });
    let deny = !overwrite.deny.contains(permissions);
    if deny {
        overwrite.deny |= permissions;
        overwrite.allow -= permissions;
    } else {
        // Back to what the room inherited, not an explicit allow (which would bypass a lock).
        overwrite.deny -= permissions;
    }
    (overwrite, deny)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_deny_flips_and_keeps_other_permissions() {
        let user = PermissionOverwriteType::Member(serenity::UserId::new(1));
        let (first, denied) = toggle_deny(&[], user, Permissions::CONNECT);
        assert!(denied);
        assert_eq!(first.deny, Permissions::CONNECT);

        let existing = [PermissionOverwrite {
            allow: Permissions::CONNECT | Permissions::SPEAK,
            deny: Permissions::STREAM,
            kind: user,
        }];
        let (second, denied) = toggle_deny(&existing, user, Permissions::CONNECT);
        assert!(denied);
        assert_eq!(second.allow, Permissions::SPEAK);
        assert_eq!(second.deny, Permissions::STREAM | Permissions::CONNECT);

        let (third, denied) = toggle_deny(&[second], user, Permissions::CONNECT);
        assert!(!denied);
        assert_eq!(third.allow, Permissions::SPEAK);
        assert_eq!(third.deny, Permissions::STREAM);
    }
}
