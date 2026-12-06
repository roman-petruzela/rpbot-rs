//! Bot administration: the `/admin` command tree. This module has `/admin` itself and `log`, `channel`,
//! `roleall`, `language` and `bot` (`restart`, `shutdown`, `backup`); the other groups live in the
//! modules of their feature (`voice`, `autorole`, `embed`, `ai`).

use anyhow::Context as _;
use poise::ChoiceParameter as _;
use poise::serenity_prelude::{self as serenity, Mentionable};

use crate::bot::{self, Context, Error, channel_mentions};
use crate::db::log_channels::LogKind;
use crate::db::{self, channels, settings::GuildSettings};
use crate::guild_log;
use crate::i18n::{self, Lang, t};

use super::reply;

/// Vytvoří zálohu databáze na disku bota.
// The database holds data of every server the bot is in, so the file stays on disk and is
// never sent to Discord.
#[poise::command(slash_command, rename = "backup")]
async fn backup(ctx: Context<'_>) -> Result<(), Error> {
    // VACUUM INTO can take longer than Discord's 3 s reply deadline on slow storage.
    ctx.defer_ephemeral().await?;
    let data = ctx.data();
    let (path, size) = db::backup(&data.pool, &data.backup_dir).await?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let content = t!(
        i18n::lang(ctx).await,
        "backup.done",
        name = name,
        size = format!("{:.1}", size as f64 / (1024.0 * 1024.0))
    );
    reply(ctx, &content).await
}

/// Nastaví kanál pro logy bota, i zvlášť pro druh událostí (bez kanálu tento kanál).
#[poise::command(slash_command)]
async fn log(
    ctx: Context<'_>,
    #[rename = "typ"]
    #[description = "Druh událostí (bez něj obecný kanál)"]
    kind: Option<LogKind>,
    #[rename = "kanál"]
    #[description = "Kanál pro logy"]
    #[channel_types("Text", "News")]
    channel: Option<serenity::GuildChannel>,
    #[rename = "vypnout"]
    #[description = "Zrušit nastavený kanál místo nastavení"]
    off: Option<bool>,
) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let id = guild_id.get() as i64;
    let pool = &ctx.data().pool;
    let lang = i18n::lang(ctx).await;
    if off.unwrap_or(false) {
        let text = match kind {
            Some(kind) => {
                db::log_channels::clear(pool, id, kind).await?;
                t!(lang, "log.off_kind", kind = kind.label(lang))
            }
            None => {
                if let Some(channel) = db::settings::log_channel(pool, id).await? {
                    db::settings::clear_log_channel(pool, id, channel).await?;
                }
                t!(lang, "log.off")
            }
        };
        tracing::info!(%guild_id, kind = kind.map(LogKind::code), "log channel removed");
        return reply(ctx, &text).await;
    }
    let channel_id = channel.map_or(ctx.channel_id(), |channel| channel.id);
    let channel = channel_id.mention();
    let (answer, logged) = match kind {
        Some(kind) => {
            db::log_channels::set(pool, id, kind, channel_id.get() as i64).await?;
            let label = kind.label(lang);
            (
                t!(lang, "log.set_kind", kind = label, channel = channel),
                t!(
                    lang,
                    "log.logged_kind",
                    kind = label,
                    user = ctx.author().mention(),
                    channel = channel
                ),
            )
        }
        None => {
            let settings = GuildSettings {
                log_channel_id: Some(channel_id.get() as i64),
                ..Default::default()
            };
            db::settings::merge(pool, id, &settings).await?;
            (
                t!(lang, "log.set", channel = channel),
                t!(
                    lang,
                    "log.logged",
                    user = ctx.author().mention(),
                    channel = channel
                ),
            )
        }
    };
    tracing::info!(%guild_id, %channel_id, kind = kind.map(LogKind::code), "log channel set");
    reply(ctx, &answer).await?;
    guild_log::send(ctx, logged);
    Ok(())
}

/// Nastavení bota a serveru (jen pro správce).
// Every admin command is a subcommand of this one. poise checks the permissions of the parent
// commands too, and Discord takes the visibility of the whole tree from the top-level command,
// so the permissions are set only here; `admin` also exempts all of them from the channel
// allowlist. Discord allows three levels: `/admin voicerooms set`.
#[poise::command(
    slash_command,
    category = "admin",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    default_member_permissions = "ADMINISTRATOR",
    subcommands(
        "super::voice::voicerooms",
        "super::autorole::autorole",
        "channel",
        "log",
        "roleall",
        "language",
        "super::embed::embed",
        "super::ai::aiconfig",
        "bot_control"
    ),
    subcommand_required
)]
pub async fn admin(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Správa celého bota (platí pro všechny servery).
#[poise::command(
    slash_command,
    rename = "bot",
    subcommands("restart", "shutdown", "backup", "super::ai::aiconfig_provider"),
    subcommand_required
)]
async fn bot_control(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Kanály, ve kterých fungují příkazy bota (prázdný seznam = všude).
#[poise::command(
    slash_command,
    subcommands("channel_add", "channel_remove", "channel_list"),
    subcommand_required
)]
async fn channel(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Povolí příkazy bota v kanálu.
#[poise::command(slash_command, rename = "add", category = "admin")]
async fn channel_add(
    ctx: Context<'_>,
    #[rename = "kanál"]
    #[description = "Kanál, kde budou příkazy fungovat"]
    #[channel_types("Text", "News", "Voice")]
    channel: serenity::GuildChannel,
) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let lang = i18n::lang(ctx).await;
    let added = channels::add(
        &ctx.data().pool,
        guild_id.get() as i64,
        channel.id.get() as i64,
    )
    .await?;
    let content = if added {
        guild_log::send(
            ctx,
            t!(
                lang,
                "channel.add.log",
                user = ctx.author().mention(),
                channel = channel.id.mention()
            ),
        );
        t!(lang, "channel.add.done", channel = channel.id.mention())
    } else {
        t!(lang, "channel.add.exists", channel = channel.id.mention())
    };
    reply(ctx, &content).await
}

/// Odebere kanál ze seznamu povolených.
#[poise::command(slash_command, rename = "remove", category = "admin")]
async fn channel_remove(
    ctx: Context<'_>,
    #[rename = "kanál"]
    #[description = "Kanál, kde příkazy přestanou fungovat"]
    #[channel_types("Text", "News", "Voice")]
    channel: serenity::GuildChannel,
) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let lang = i18n::lang(ctx).await;
    let pool = &ctx.data().pool;
    let removed = channels::remove(pool, guild_id.get() as i64, channel.id.get() as i64).await?;
    let mut content = if removed {
        guild_log::send(
            ctx,
            t!(
                lang,
                "channel.remove.log",
                user = ctx.author().mention(),
                channel = channel.id.mention()
            ),
        );
        t!(lang, "channel.remove.done", channel = channel.id.mention())
    } else {
        t!(
            lang,
            "channel.remove.missing",
            channel = channel.id.mention()
        )
    };
    if removed
        && channels::list(pool, guild_id.get() as i64)
            .await?
            .is_empty()
    {
        content.push(' ');
        content.push_str(&t!(lang, "channel.remove.now_empty"));
    }
    reply(ctx, &content).await
}

/// Vypíše kanály, ve kterých fungují příkazy bota.
#[poise::command(slash_command, rename = "list", category = "admin")]
async fn channel_list(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let ids = channels::list(&ctx.data().pool, guild_id.get() as i64).await?;
    let lang = i18n::lang(ctx).await;
    let content = if ids.is_empty() {
        t!(lang, "channel.list.empty")
    } else {
        t!(lang, "channel.list.some", channels = channel_mentions(&ids))
    };
    reply(ctx, &content).await
}

/// Discord's page size limit for listing guild members.
const MEMBERS_PAGE: u64 = 1000;

/// Přidá roli všem členům serveru (kromě botů).
// Lists members over HTTP page by page instead of the GUILD_MEMBERS gateway intent, so no
// member cache is kept. The endpoint still needs "Server Members Intent" in the Developer Portal.
// shortcut: no guard against two runs at once (the second one only skips); add one if it hurts.
#[poise::command(slash_command, required_bot_permissions = "MANAGE_ROLES")]
async fn roleall(
    ctx: Context<'_>,
    #[description = "Role, kterou dostanou všichni členové"] role: serenity::Role,
) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    // Assigning roles takes long on big servers, Discord's reply deadline is 3 s.
    ctx.defer_ephemeral().await?;
    let lang = i18n::lang(ctx).await;
    if let Some(problem) = super::role_problem(ctx, guild_id, &role, lang).await? {
        return reply(ctx, &problem).await;
    }

    let reason = format!("/roleall by {}", ctx.author().name);
    let (mut added, mut skipped, mut failed) = (0, 0, 0);
    let mut after = None;
    loop {
        let page = match guild_id.members(ctx, Some(MEMBERS_PAGE), after).await {
            Ok(page) => page,
            Err(err) if after.is_none() && is_forbidden(&err) => {
                tracing::warn!(%guild_id, "cannot list members: {err}");
                return reply(ctx, &t!(lang, "roleall.members_forbidden")).await;
            }
            Err(err) => return Err(err.into()),
        };
        let full_page = page.len() as u64 == MEMBERS_PAGE;
        after = page.last().map(|member| member.user.id);
        for member in page {
            if member.user.bot {
                continue;
            }
            if member.roles.contains(&role.id) {
                skipped += 1;
                continue;
            }
            // Rate limits are handled by serenity, it waits instead of failing.
            match ctx
                .http()
                .add_member_role(guild_id, member.user.id, role.id, Some(&reason))
                .await
            {
                Ok(()) => added += 1,
                Err(err) => {
                    failed += 1;
                    tracing::warn!(%guild_id, user = %member.user.id, "cannot add role: {err}");
                }
            }
        }
        if !full_page {
            break;
        }
    }

    let summary = t!(
        lang,
        "roleall.summary",
        added = added,
        skipped = skipped,
        failed = failed
    );
    tracing::info!(%guild_id, role = %role.id, added, skipped, failed, "roleall finished");
    guild_log::send(
        ctx,
        t!(
            lang,
            "roleall.log",
            user = ctx.author().mention(),
            role = role.mention(),
            summary = summary
        ),
    );
    // After 15 minutes the interaction token expires; the result is still in the log channel.
    reply(ctx, &t!(lang, "roleall.done", summary = summary)).await
}

fn is_forbidden(err: &serenity::Error) -> bool {
    matches!(err, serenity::Error::Http(http) if http.status_code() == Some(serenity::StatusCode::FORBIDDEN))
}

/// Restartuje bota.
// Any admin may restart: the process exits with code 75 and the service manager starts it again
// (instead of the Python bot's `os.execv`), so it is only a short outage for every server.
#[poise::command(slash_command)]
async fn restart(ctx: Context<'_>) -> Result<(), Error> {
    stop(ctx, true).await
}

/// Vypne bota.
// Owners only: the bot stays off for every server until someone starts it on the host.
#[poise::command(slash_command, owners_only)]
async fn shutdown(ctx: Context<'_>) -> Result<(), Error> {
    stop(ctx, false).await
}

async fn stop(ctx: Context<'_>, restart: bool) -> Result<(), Error> {
    let lang = i18n::lang(ctx).await;
    let (reply_text, log_text) = if restart {
        (
            t!(lang, "stop.restart.reply"),
            t!(lang, "stop.restart.log", user = ctx.author().mention()),
        )
    } else {
        (
            t!(lang, "stop.shutdown.reply"),
            t!(lang, "stop.shutdown.log", user = ctx.author().mention()),
        )
    };
    tracing::info!(user = %ctx.author().name, restart, "shutdown requested by command");
    reply(ctx, &reply_text).await?;
    // Awaited: the process exits right after the disconnect.
    guild_log::send_now(ctx, &log_text).await;
    bot::shut_down(ctx, restart).await;
    Ok(())
}

/// Nastaví jazyk bota na tomto serveru (odpovědi i logy).
#[poise::command(slash_command)]
async fn language(
    ctx: Context<'_>,
    #[rename = "jazyk"]
    #[description = "Jazyk odpovědí a logů"]
    language: Lang,
) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    db::settings::set_language(&ctx.data().pool, guild_id.get() as i64, language.code()).await?;
    tracing::info!(%guild_id, language = language.code(), "language set");
    // Answers and logs already use the new language.
    let name = language.name();
    reply(ctx, &t!(language, "language.set", language = name)).await?;
    guild_log::send(
        ctx,
        t!(
            language,
            "language.log",
            user = ctx.author().mention(),
            language = name
        ),
    );
    Ok(())
}
