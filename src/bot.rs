//! Discord client: poise framework setup, shared state, error handling and shutdown.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use poise::serenity_prelude as serenity;
use poise::{CreateReply, FrameworkError};
use sqlx::SqlitePool;

use crate::config::Config;

/// State shared by all commands and event handlers.
pub struct Data {
    pub started_at: Instant,
    pub pool: SqlitePool,
    pub backup_dir: PathBuf,
}

pub type Error = anyhow::Error;
pub type Context<'a> = poise::Context<'a, Data, Error>;

/// Set when the framework setup (command registration) fails, so `run` can report it.
static SETUP_FAILED: AtomicBool = AtomicBool::new(false);

/// Connects to Discord and runs until a shutdown signal arrives or the gateway fails.
pub async fn run(config: &Config, token: String, pool: SqlitePool) -> Result<()> {
    let dev_guild = config.discord.dev_guild_id.map(serenity::GuildId::new);
    let started_at = Instant::now();
    let backup_dir = config.database.backup_dir.clone();

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: crate::commands::all(),
            on_error: |error| Box::pin(on_error(error)),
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
                Ok(Data {
                    started_at,
                    pool,
                    backup_dir,
                })
            })
        })
        .build();

    // Slash commands need no privileged intents; later phases add only what they use.
    let intents = serenity::GatewayIntents::GUILDS;
    let mut client = serenity::ClientBuilder::new(token, intents)
        .framework(framework)
        .await
        .context("cannot create Discord client")?;

    let shard_manager = client.shard_manager.clone();
    tokio::spawn(async move {
        wait_for_shutdown_signal().await;
        tracing::info!("shutdown signal received, disconnecting");
        shard_manager.shutdown_all().await;
    });

    client.start().await.context("Discord gateway error")?;

    if SETUP_FAILED.load(Ordering::Relaxed) {
        bail!("bot setup failed, see the error above");
    }
    tracing::info!("disconnected cleanly");
    Ok(())
}

async fn on_error(error: FrameworkError<'_, Data, Error>) {
    match error {
        FrameworkError::Setup {
            error, framework, ..
        } => {
            // Without a successful setup poise never handles events, so stop instead of hanging.
            tracing::error!("setup failed: {error:#}");
            SETUP_FAILED.store(true, Ordering::Relaxed);
            framework.shard_manager().shutdown_all().await;
        }
        FrameworkError::Command { error, ctx, .. } => {
            tracing::error!(command = %ctx.command().qualified_name, "command failed: {error:#}");
            let reply = CreateReply::default()
                .content("Při zpracování příkazu nastala chyba.")
                .ephemeral(true);
            if let Err(err) = ctx.send(reply).await {
                tracing::warn!("cannot send error reply: {err}");
            }
        }
        other => {
            if let Err(err) = poise::builtins::on_error(other).await {
                tracing::error!("error while handling framework error: {err}");
            }
        }
    }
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
