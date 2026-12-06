mod ai;
mod audit;
mod bot;
mod commands;
mod config;
mod db;
mod events;
mod guild_log;
mod i18n;
mod import;
mod logging;
mod music;
mod panic;
mod voice_rooms;

use std::process::ExitCode;

use anyhow::{Context, Result};
use mimalloc::MiMalloc;

use crate::bot::Shutdown;
use crate::config::Config;

/// Exit code asking the service manager for a restart (`EX_TEMPFAIL`); 0 means stay stopped.
const RESTART_EXIT_CODE: u8 = 75;

// mimalloc: lower fragmentation and faster than musl's malloc.
#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

#[tokio::main]
async fn main() -> Result<ExitCode> {
    // `.env` is optional: in production the service manager provides the environment.
    match dotenvy::dotenv() {
        Err(err) if !err.not_found() => return Err(err).context("cannot load .env"),
        _ => {}
    }

    let import = import::parse_args(std::env::args().skip(1))?;
    let config = Config::load(&Config::path())?;
    // Checked before logging starts so a missing token fails fast; the offline import needs none.
    let token = match import {
        Some(_) => String::new(),
        None => config::discord_token()?,
    };
    // Dropped at the end of main, which flushes the log file.
    let _log_guard = logging::init(&config.logging)?;
    panic::install(config.logging.dir.clone());

    tracing::info!(version = env!("CARGO_PKG_VERSION"), "rpbot starting");
    tracing::debug!(?config, "configuration loaded");

    let pool = db::connect(&config.database).await?;
    let result = match &import {
        Some(args) => import::run(&pool, args).await.map(|()| Shutdown::Stop),
        None => {
            let log_dir = &config.logging.dir;
            let unclean_exit = panic::start_run(log_dir).unwrap_or_else(|err| {
                tracing::warn!("cannot check the run marker: {err}");
                None
            });
            if unclean_exit.is_some() {
                tracing::warn!(crash_logs = ?unclean_exit, "previous run ended unexpectedly");
            }
            let result = bot::run(&config, token, pool.clone(), unclean_exit).await;
            // A fatal error keeps the marker, so the next start reports it too.
            if result.is_ok()
                && let Err(err) = panic::end_run(log_dir)
            {
                tracing::warn!("cannot remove the run marker: {err}");
            }
            result
        }
    };
    if let Err(err) = &result {
        tracing::error!("fatal: {err:#}");
    }
    // Waits for running queries and checkpoints the WAL into the database file.
    pool.close().await;
    tracing::info!("database closed");
    Ok(match result? {
        Shutdown::Stop => ExitCode::SUCCESS,
        Shutdown::Restart => {
            tracing::info!("exiting with code {RESTART_EXIT_CODE} to be restarted");
            ExitCode::from(RESTART_EXIT_CODE)
        }
    })
}
