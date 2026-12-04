//! Static configuration (`config.toml`) and secrets (environment / `.env`).
//!
//! The bot only ever reads `config.toml`. Anything that changes at runtime
//! lives in the database instead.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

const DEFAULT_CONFIG_PATH: &str = "config.toml";
const TOKEN_PLACEHOLDER: &str = "your_discord_bot_token";

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub discord: DiscordConfig,
    pub logging: LoggingConfig,
    pub database: DatabaseConfig,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DatabaseConfig {
    /// SQLite database file; created (with its directory) on first start.
    pub path: PathBuf,
    /// Directory for `/backup` snapshots.
    pub backup_dir: PathBuf,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            path: "data/rpbot.db".into(),
            backup_dir: "data/backups".into(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiscordConfig {
    /// Register slash commands only in this guild (updates instantly).
    /// When unset, commands are registered globally.
    pub dev_guild_id: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoggingConfig {
    /// Default filter directive; `RUST_LOG` overrides it when set.
    pub level: String,
    /// Directory for daily log files and crash logs.
    pub dir: PathBuf,
    /// How many daily log files to keep.
    pub keep_days: usize,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: "info".into(),
            dir: "logs".into(),
            keep_days: 14,
        }
    }
}

impl Config {
    /// Path from `RPBOT_CONFIG`, or `config.toml` in the working directory.
    pub fn path() -> PathBuf {
        std::env::var_os("RPBOT_CONFIG").map_or_else(|| DEFAULT_CONFIG_PATH.into(), PathBuf::from)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| {
            format!(
                "cannot read config file {} (copy config.example.toml to start)",
                path.display()
            )
        })?;
        Self::parse(&text).with_context(|| format!("invalid config file {}", path.display()))
    }

    fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text)?;
        if config.logging.keep_days == 0 {
            bail!("logging.keep_days must be at least 1");
        }
        Ok(config)
    }
}

/// Reads `DISCORD_TOKEN` from the environment.
pub fn discord_token() -> Result<String> {
    let raw = std::env::var("DISCORD_TOKEN")
        .context("DISCORD_TOKEN is not set (put it into .env or the service environment)")?;
    validate_token(&raw).map(str::to_owned)
}

fn validate_token(raw: &str) -> Result<&str> {
    let token = raw.trim();
    if token.is_empty() || token == TOKEN_PLACEHOLDER {
        bail!("DISCORD_TOKEN is empty or still the placeholder value");
    }
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_uses_defaults() {
        let config = Config::parse("").unwrap();
        assert_eq!(config.discord.dev_guild_id, None);
        assert_eq!(config.logging.level, "info");
        assert_eq!(config.logging.dir, PathBuf::from("logs"));
        assert_eq!(config.logging.keep_days, 14);
        assert_eq!(config.database.path, PathBuf::from("data/rpbot.db"));
        assert_eq!(config.database.backup_dir, PathBuf::from("data/backups"));
    }

    #[test]
    fn example_config_parses() {
        Config::parse(include_str!("../config.example.toml")).unwrap();
    }

    #[test]
    fn full_config_parses() {
        let config = Config::parse(
            r#"
            [discord]
            dev_guild_id = 123456789012345678

            [logging]
            level = "debug,serenity=warn"
            dir = "/var/log/rpbot"
            keep_days = 3

            [database]
            path = "/var/lib/rpbot/rpbot.db"
            backup_dir = "/var/lib/rpbot/backups"
            "#,
        )
        .unwrap();
        assert_eq!(
            config.database.path,
            PathBuf::from("/var/lib/rpbot/rpbot.db")
        );
        assert_eq!(
            config.database.backup_dir,
            PathBuf::from("/var/lib/rpbot/backups")
        );

        assert_eq!(config.discord.dev_guild_id, Some(123456789012345678));
        assert_eq!(config.logging.level, "debug,serenity=warn");
        assert_eq!(config.logging.dir, PathBuf::from("/var/log/rpbot"));
        assert_eq!(config.logging.keep_days, 3);
    }

    #[test]
    fn unknown_key_is_rejected() {
        assert!(Config::parse("[logging]\nlevle = \"info\"").is_err());
    }

    #[test]
    fn zero_keep_days_is_rejected() {
        assert!(Config::parse("[logging]\nkeep_days = 0").is_err());
    }

    #[test]
    fn token_validation() {
        assert_eq!(validate_token("  abc.def  ").unwrap(), "abc.def");
        assert!(validate_token("   ").is_err());
        assert!(validate_token(TOKEN_PLACEHOLDER).is_err());
    }
}
