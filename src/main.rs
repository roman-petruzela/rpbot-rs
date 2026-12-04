mod bot;
mod commands;
mod config;
mod db;
mod guild_log;
mod import;
mod logging;
mod panic;

use anyhow::{Context, Result};
use mimalloc::MiMalloc;

use crate::config::Config;

// mimalloc: lower fragmentation and faster than musl's malloc.
#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

#[tokio::main]
async fn main() -> Result<()> {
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
        Some(args) => import::run(&pool, args).await,
        None => bot::run(&config, token, pool.clone()).await,
    };
    if let Err(err) = &result {
        tracing::error!("fatal: {err:#}");
    }
    // Waits for running queries and checkpoints the WAL into the database file.
    pool.close().await;
    tracing::info!("database closed");
    result
}
