mod config;
mod logging;
mod panic;

use anyhow::{Context, Result};
use mimalloc::MiMalloc;

use crate::config::Config;

// mimalloc: lower fragmentation and faster than musl's malloc on the phone.
#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

fn main() -> Result<()> {
    // `.env` is optional: on the phone the service manager provides the environment.
    match dotenvy::dotenv() {
        Err(err) if !err.not_found() => return Err(err).context("cannot load .env"),
        _ => {}
    }

    let config = Config::load(&Config::path())?;
    let _token = config::discord_token()?;
    let _log_guard = logging::init(&config.logging)?;
    panic::install(config.logging.dir.clone());

    tracing::info!(version = env!("CARGO_PKG_VERSION"), "rpbot starting");
    tracing::debug!(?config, "configuration loaded");
    Ok(())
}
