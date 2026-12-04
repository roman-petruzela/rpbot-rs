mod bot;
mod commands;
mod config;
mod db;
mod logging;
mod panic;

use anyhow::{Context, Result};
use mimalloc::MiMalloc;

use crate::config::Config;

// mimalloc: lower fragmentation and faster than musl's malloc on the phone.
#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

#[tokio::main]
async fn main() -> Result<()> {
    // `.env` is optional: on the phone the service manager provides the environment.
    match dotenvy::dotenv() {
        Err(err) if !err.not_found() => return Err(err).context("cannot load .env"),
        _ => {}
    }

    let config = Config::load(&Config::path())?;
    let token = config::discord_token()?;
    // Dropped at the end of main, which flushes the log file.
    let _log_guard = logging::init(&config.logging)?;
    panic::install(config.logging.dir.clone());

    tracing::info!(version = env!("CARGO_PKG_VERSION"), "rpbot starting");
    tracing::debug!(?config, "configuration loaded");

    let pool = db::connect(&config.database).await?;
    let result = bot::run(&config, token, pool.clone()).await;
    if let Err(err) = &result {
        tracing::error!("fatal: {err:#}");
    }
    // Waits for running queries and checkpoints the WAL into the database file.
    pool.close().await;
    tracing::info!("database closed");
    result
}
