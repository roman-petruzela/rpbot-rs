//! Discord client: poise framework setup, shared state, error handling and shutdown.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use poise::serenity_prelude::{self as serenity, Mentionable};
use poise::{CreateReply, FrameworkError};
use songbird::SerenityInit;
use sqlx::SqlitePool;

use crate::ai::Ai;
use crate::config::Config;
use crate::db::channels;
use crate::db::log_channels::LogKind;
use crate::guild_log;
use crate::i18n::{self, Lang, t};
use crate::music::Music;

/// State shared by all commands and event handlers.
pub struct Data {
    pub started_at: Instant,
    pub pool: SqlitePool,
    pub backup_dir: PathBuf,
    /// `None` when no AI provider is configured.
    pub ai: Option<Ai>,
    pub music: Music,
    /// Recent messages, for logging the text of deleted and edited ones.
    pub messages: crate::audit::MessageCache,
}

pub type Error = anyhow::Error;
pub type Context<'a> = poise::Context<'a, Data, Error>;
pub type ApplicationContext<'a> = poise::ApplicationContext<'a, Data, Error>;

/// Set when the framework setup (command registration) fails, so `run` can report it.
static SETUP_FAILED: AtomicBool = AtomicBool::new(false);
/// Set by `/admin bot restart` before it disconnects the bot.
static RESTART_REQUESTED: AtomicBool = AtomicBool::new(false);

/// How the bot stopped without an error.
#[derive(Debug, PartialEq)]
pub enum Shutdown {
    /// Signal or `/admin bot shutdown`: stay stopped.
    Stop,
    /// `/admin bot restart`: the service manager should start the bot again.
    Restart,
}

/// Disconnects the bot like a shutdown signal; `run` then returns `restart` as the result.
pub async fn shut_down(ctx: Context<'_>, restart: bool) {
    RESTART_REQUESTED.store(restart, Ordering::Relaxed);
    crate::music::leave_all(ctx.data().music.songbird()).await;
    ctx.framework().shard_manager().shutdown_all().await;
}

/// Discord's JSON error code for a deleted or unknown channel.
pub const UNKNOWN_CHANNEL: isize = 10003;
/// Discord's JSON error code for a deleted or unknown role.
pub const UNKNOWN_ROLE: isize = 10011;

/// Discord's JSON error code of a failed API request (e.g. 10003 Unknown Channel).
pub fn discord_error_code(err: &serenity::Error) -> Option<isize> {
    match err {
        serenity::Error::Http(serenity::HttpError::UnsuccessfulRequest(response)) => {
            Some(response.error.code)
        }
        _ => None,
    }
}

/// Connects to Discord and runs until a shutdown signal arrives or the gateway fails.
/// `unclean_exit`: crash logs of a previous run that did not shut down cleanly, announced
/// in the log channels after connecting.
pub async fn run(
    config: &Config,
    token: String,
    pool: SqlitePool,
    unclean_exit: Option<Vec<String>>,
) -> Result<Shutdown> {
    let dev_guild = config.discord.dev_guild_id.map(serenity::GuildId::new);
    let started_at = Instant::now();
    let backup_dir = config.database.backup_dir.clone();
    let ai = Ai::new(&config.ai)?;
    let music_config = config.music.clone();
    // Created before the client, so the shutdown signal handler can leave voice channels too.
    let songbird = songbird::Songbird::serenity();
    let voice = songbird.clone();

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: {
                let mut commands = crate::commands::all();
                i18n::localize_commands(&mut commands);
                commands
            },
            on_error: |error| Box::pin(on_error(error)),
            event_handler: |framework, event| Box::pin(crate::events::handle(framework, event)),
            command_check: Some(|ctx| Box::pin(channel_allowed(ctx))),
            pre_command: |ctx| {
                Box::pin(async move {
                    let lang = i18n::lang(ctx).await;
                    guild_log::send_kind(
                        ctx,
                        LogKind::Commands,
                        t!(
                            lang,
                            "event.command",
                            command = &ctx.command().qualified_name,
                            user = ctx.author().mention(),
                            channel = ctx.channel_id().mention()
                        ),
                    );
                })
            },
            ..Default::default()
        })
        .setup(move |ctx, ready, framework| {
            Box::pin(async move {
                tracing::info!(user = %ready.user.name, guilds = ready.guilds.len(), "connected to Discord");
                let commands = &framework.options().commands;
                match dev_guild {
                    Some(guild) => poise::builtins::register_in_guild(ctx, commands, guild).await,
                    None => poise::builtins::register_globally(ctx, commands).await,
                }
                .context("cannot register slash commands")?;
                tracing::info!(count = commands.len(), ?dev_guild, "slash commands registered");
                guild_log::broadcast(
                    ctx.http.clone(),
                    pool.clone(),
                    move |lang| {
                        startup_message(lang, env!("CARGO_PKG_VERSION"), unclean_exit.as_deref())
                    },
                );
                let music = Music::new(
                    &music_config,
                    pool.clone(),
                    ctx.http.clone(),
                    ctx.cache.clone(),
                    voice,
                );
                Ok(Data {
                    started_at,
                    pool,
                    backup_dir,
                    ai,
                    music,
                    messages: Default::default(),
                })
            })
        })
        .build();

    // Only what is used. The privileged ones ("Server Members Intent" and "Message Content
    // Intent" in the Developer Portal): GUILD_MEMBERS for the auto-role and member logs,
    // MESSAGE_CONTENT for the text of logged messages and for AI. GUILD_VOICE_STATES is for
    // temporary voice rooms, music and voice logs.
    let intents = serenity::GatewayIntents::GUILDS
        | serenity::GatewayIntents::GUILD_MEMBERS
        | serenity::GatewayIntents::GUILD_VOICE_STATES
        | serenity::GatewayIntents::GUILD_MESSAGES
        | serenity::GatewayIntents::MESSAGE_CONTENT;
    let mut client = serenity::ClientBuilder::new(token, intents)
        .framework(framework)
        .register_songbird_with(songbird.clone())
        .await
        .context("cannot create Discord client")?;

    let shard_manager = client.shard_manager.clone();
    tokio::spawn(async move {
        wait_for_shutdown_signal().await;
        tracing::info!("shutdown signal received, disconnecting");
        crate::music::leave_all(&songbird).await;
        shard_manager.shutdown_all().await;
    });

    client.start().await.context("Discord gateway error")?;

    if SETUP_FAILED.load(Ordering::Relaxed) {
        bail!("bot setup failed, see the error above");
    }
    tracing::info!("disconnected cleanly");
    Ok(if RESTART_REQUESTED.load(Ordering::Relaxed) {
        Shutdown::Restart
    } else {
        Shutdown::Stop
    })
}

async fn on_error(error: FrameworkError<'_, Data, Error>) {
    if let FrameworkError::Setup {
        error, framework, ..
    } = error
    {
        // Without a successful setup poise never handles events, so stop instead of hanging.
        tracing::error!("setup failed: {error:#}");
        SETUP_FAILED.store(true, Ordering::Relaxed);
        framework.shard_manager().shutdown_all().await;
        return;
    }
    let Some(ctx) = error.ctx() else {
        // No command to answer: event handler errors, unknown interactions, prefix-only errors.
        tracing::error!("{error}");
        return;
    };
    let command = ctx.command().qualified_name.as_ref();
    let user = ctx.author().name.as_str();
    let lang = i18n::lang(ctx).await;
    // Who and where, for the guild's log channel.
    let origin = t!(
        lang,
        "error.origin",
        command = command,
        user = ctx.author().mention(),
        channel = ctx.channel_id().mention()
    );
    // Only what the guild's admins can act on goes to the log channel.
    let mut log = None;
    let message = match &error {
        FrameworkError::Command { error, .. } => {
            tracing::error!(command, user, "command failed: {error:#}");
            log = Some(t!(
                lang,
                "error.log_failed",
                origin = origin,
                error = format!("{error:#}")
            ));
            t!(lang, "error.generic")
        }
        FrameworkError::CommandPanic { payload, .. } => {
            // The panic hook has already written the crash log with a backtrace.
            tracing::error!(command, user, ?payload, "command panicked");
            log = Some(t!(lang, "error.log_panic", origin = origin));
            t!(lang, "error.internal")
        }
        FrameworkError::CommandCheckFailed {
            error: Some(error), ..
        } => {
            tracing::error!(command, user, "command check failed: {error:#}");
            log = Some(t!(
                lang,
                "error.log_failed",
                origin = origin,
                error = format!("{error:#}")
            ));
            t!(lang, "error.generic")
        }
        FrameworkError::CommandCheckFailed { error: None, .. } => {
            // The only check returning `false` is the channel allowlist.
            let allowed = match ctx.guild_id() {
                Some(guild_id) => channels::list(&ctx.data().pool, guild_id.get() as i64).await,
                None => Ok(Vec::new()),
            };
            match allowed {
                Ok(ids) if !ids.is_empty() => {
                    t!(lang, "error.allowlist", channels = channel_mentions(&ids))
                }
                _ => t!(lang, "error.not_here"),
            }
        }
        FrameworkError::ArgumentParse { error, input, .. } => {
            tracing::info!(command, user, ?input, "invalid argument: {error}");
            t!(lang, "error.argument")
        }
        FrameworkError::CommandStructureMismatch { description, .. } => {
            tracing::warn!(command, "command structure mismatch: {description}");
            t!(lang, "error.updating")
        }
        FrameworkError::CooldownHit {
            remaining_cooldown, ..
        } => t!(
            lang,
            "error.cooldown",
            seconds = remaining_cooldown.as_secs().max(1)
        ),
        FrameworkError::MissingBotPermissions {
            missing_permissions,
            ..
        } => {
            tracing::warn!(command, %missing_permissions, "bot is missing permissions");
            t!(
                lang,
                "error.bot_permissions",
                permissions = permission_names(lang, *missing_permissions)
            )
        }
        FrameworkError::MissingUserPermissions { .. } => {
            tracing::warn!(command, user, "user is missing permissions");
            log = Some(t!(lang, "error.log_permissions", origin = origin));
            t!(lang, "error.admins_only")
        }
        FrameworkError::NotAnOwner { .. } => {
            tracing::warn!(command, user, "non-owner used an owners-only command");
            log = Some(t!(lang, "error.log_owner_only", origin = origin));
            t!(lang, "error.owner_only")
        }
        FrameworkError::GuildOnly { .. } => t!(lang, "error.guild_only"),
        FrameworkError::DmOnly { .. } => t!(lang, "error.dm_only"),
        FrameworkError::NsfwOnly { .. } => t!(lang, "error.nsfw_only"),
        other => {
            tracing::error!(command, "{other}");
            t!(lang, "error.generic")
        }
    };
    let reply = CreateReply::default().content(message).ephemeral(true);
    if let Err(err) = ctx.send(reply).await {
        tracing::warn!(command, "cannot send error reply: {err}");
    }
    if let Some(text) = log {
        guild_log::send_kind(ctx, LogKind::Errors, text);
    }
}

fn startup_message(lang: Lang, version: &str, unclean_exit: Option<&[String]>) -> String {
    let mut text = t!(lang, "startup.online", version = version);
    if let Some(crash_logs) = unclean_exit {
        text.push('\n');
        text.push_str(&t!(lang, "startup.unclean"));
        // Only file names: the content may hold data of other servers.
        if !crash_logs.is_empty() {
            let names: Vec<_> = crash_logs.iter().map(|name| format!("`{name}`")).collect();
            text.push(' ');
            text.push_str(&t!(lang, "startup.crash_logs", names = names.join(", ")));
        }
    }
    text
}

/// Channel allowlist: outside DMs, commands other than admin ones (and `/voice`, used in the
/// voice room's own chat) only run in the guild's allowed channels. An empty list allows every channel.
async fn channel_allowed(ctx: Context<'_>) -> Result<bool, Error> {
    let Some(guild_id) = ctx.guild_id() else {
        return Ok(true);
    };
    // Subcommands inherit the category of their parent (e.g. `/admin channel add`).
    let exempt = std::iter::once(ctx.command())
        .chain(ctx.parent_commands().iter().copied())
        .any(|command| command.category.as_deref().is_some_and(is_exempt_category));
    if exempt {
        return Ok(true);
    }
    let allowed = channels::list(&ctx.data().pool, guild_id.get() as i64).await?;
    Ok(is_allowed(&allowed, ctx.channel_id().get() as i64))
}

fn is_exempt_category(category: &str) -> bool {
    matches!(category, "admin" | "room")
}

fn is_allowed(allowed: &[i64], channel_id: i64) -> bool {
    allowed.is_empty() || allowed.contains(&channel_id)
}

/// `<#id>` mentions, rendered by Discord as clickable channel names.
pub fn channel_mentions(ids: &[i64]) -> String {
    ids.iter()
        .map(|id| format!("<#{id}>"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Permission names as shown in the Czech Discord client; unknown ones, and every permission
/// in other languages, use Serenity's English names.
pub(crate) fn permission_names(lang: Lang, permissions: serenity::Permissions) -> String {
    use serenity::Permissions as P;
    permissions
        .iter()
        .map(|permission| match (lang, permission) {
            (Lang::Cs, P::ADMINISTRATOR) => "Správce".to_owned(),
            (Lang::Cs, P::MANAGE_ROLES) => "Spravovat role".to_owned(),
            (Lang::Cs, P::VIEW_CHANNEL) => "Zobrazit kanály".to_owned(),
            (Lang::Cs, P::SEND_MESSAGES) => "Posílat zprávy".to_owned(),
            (Lang::Cs, P::EMBED_LINKS) => "Vkládat odkazy".to_owned(),
            (Lang::Cs, P::ATTACH_FILES) => "Přikládat soubory".to_owned(),
            (_, other) => other.get_permission_names().join(", "),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Resolves on SIGINT (Ctrl+C) or SIGTERM (service manager stop).
async fn wait_for_shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    let mut sigterm = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        Ok(signal) => signal,
        Err(err) => {
            tracing::error!("cannot listen for SIGTERM: {err}");
            if let Err(err) = ctrl_c.await {
                tracing::error!("cannot listen for Ctrl+C: {err}");
                std::future::pending::<()>().await;
            }
            return;
        }
    };
    tokio::select! {
        result = ctrl_c => if let Err(err) = result {
            tracing::error!("cannot listen for Ctrl+C: {err}");
            std::future::pending::<()>().await;
        },
        _ = sigterm.recv() => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_messages() {
        assert_eq!(
            startup_message(Lang::Cs, "1.0.0", None),
            "Bot je online (verze 1.0.0)."
        );
        assert!(startup_message(Lang::Cs, "1.0.0", Some(&[])).ends_with("výpadek napájení)."));
        assert!(
            startup_message(Lang::En, "1.0.0", Some(&["crash-a.log".into()]))
                .ends_with("Crash logs: `crash-a.log`.")
        );
    }

    #[test]
    fn allowlist() {
        assert!(is_allowed(&[], 1));
        assert!(is_allowed(&[1, 2], 2));
        assert!(!is_allowed(&[1, 2], 3));
        assert_eq!(channel_mentions(&[1, 2]), "<#1>, <#2>");
    }

    #[test]
    fn admin_and_room_commands_skip_the_allowlist() {
        assert!(is_exempt_category("admin"));
        assert!(is_exempt_category("room"));
        assert!(!is_exempt_category("music"));
    }

    #[test]
    fn permission_names_are_czech_with_english_fallback() {
        let permissions = serenity::Permissions::MANAGE_ROLES
            | serenity::Permissions::ATTACH_FILES
            | serenity::Permissions::KICK_MEMBERS;
        assert_eq!(
            permission_names(Lang::Cs, permissions),
            "Kick Members, Přikládat soubory, Spravovat role"
        );
        assert_eq!(
            permission_names(Lang::En, permissions),
            "Kick Members, Attach Files, Manage Roles"
        );
    }
}
