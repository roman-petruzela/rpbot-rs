//! Tracing setup: console output plus daily rotated files `<dir>/rpbot.YYYY-MM-DD.log`.

use anyhow::{Context, Result};
use tracing_appender::non_blocking::{NonBlockingBuilder, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

use crate::config::LoggingConfig;

/// Installs the global subscriber. Keep the returned guard alive until shutdown:
/// dropping it flushes buffered lines to the log file.
pub fn init(config: &LoggingConfig) -> Result<WorkerGuard> {
    let filter = build_filter(std::env::var("RUST_LOG").ok().as_deref(), &config.level)?;

    std::fs::create_dir_all(&config.dir)
        .with_context(|| format!("cannot create log directory {}", config.dir.display()))?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("rpbot")
        .filename_suffix("log")
        .max_log_files(config.keep_days)
        .build(&config.dir)
        .context("cannot open log file")?;
    // File writes happen on a background thread; lossy=false so no line is dropped under load.
    let (file_writer, guard) = NonBlockingBuilder::default().lossy(false).finish(appender);

    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(file_writer),
        )
        .try_init()
        .context("cannot install tracing subscriber")?;

    Ok(guard)
}

/// `RUST_LOG` wins over the configured level when it is set and non-empty.
fn build_filter(rust_log: Option<&str>, configured: &str) -> Result<EnvFilter> {
    match rust_log.map(str::trim).filter(|s| !s.is_empty()) {
        Some(directives) => EnvFilter::try_new(directives).context("invalid RUST_LOG"),
        None => EnvFilter::try_new(configured).context("invalid logging.level in config"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_log_overrides_config() {
        let filter = build_filter(Some("warn"), "debug").unwrap();
        assert_eq!(filter.to_string(), "warn");
    }

    #[test]
    fn empty_rust_log_falls_back_to_config() {
        let filter = build_filter(Some("  "), "debug").unwrap();
        assert_eq!(filter.to_string(), "debug");
    }

    #[test]
    fn invalid_level_is_rejected() {
        assert!(build_filter(None, "info,serenity=loud").is_err());
    }
}
