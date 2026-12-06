//! Static configuration (`config.toml`) and secrets (environment / `.env`).
//!
//! The bot only ever reads `config.toml`. Anything that changes at runtime
//! lives in the database instead.

use std::collections::BTreeMap;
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
    pub ai: AiConfig,
    pub music: MusicConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MusicConfig {
    /// yt-dlp executable (name in `PATH` or a full path).
    pub yt_dlp: String,
    /// Extra yt-dlp arguments, e.g. `["--cookies", "cookies.txt"]`.
    pub yt_dlp_args: Vec<String>,
    /// Leave the voice channel after this long with an empty queue.
    pub idle_disconnect_secs: u64,
    /// Leave the voice channel after this long without people in it.
    pub alone_disconnect_secs: u64,
    /// Maximum number of tracks in a guild's queue.
    pub max_queue: u32,
    /// Sound played by `/jumpscare`; the command is unavailable when unset.
    pub jumpscare_sound: Option<PathBuf>,
}

impl Default for MusicConfig {
    fn default() -> Self {
        Self {
            yt_dlp: "yt-dlp".into(),
            yt_dlp_args: Vec::new(),
            idle_disconnect_secs: 600,
            alone_disconnect_secs: 60,
            max_queue: 100,
            jumpscare_sound: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AiConfig {
    /// Provider used until the bot owner picks another one with `/admin bot provider`.
    pub default_provider: String,
    pub system_prompt: String,
    /// Only messages younger than this go into the prompt as context.
    pub history_hours: u32,
    /// At most this many earlier messages go into the prompt (Discord allows 1–100).
    pub history_messages: u8,
    /// Probability (0–1) of an unprompted reply in auto-reply channels.
    pub auto_reply_chance: f64,
    /// Minimum time between two AI replies in one channel.
    pub min_interval_secs: u64,
    /// Limit for a whole answer, including retries and fallback models.
    pub timeout_secs: u64,
    /// Retries of one model after a temporary error (rate limit, server error).
    pub max_retries: u32,
    /// Empty: AI is disabled and the bot does not ask for the Message Content intent.
    pub providers: BTreeMap<String, ProviderConfig>,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            default_provider: String::new(),
            system_prompt: "You are a friendly Discord bot. Keep responses concise and useful."
                .into(),
            history_hours: 12,
            history_messages: 50,
            auto_reply_chance: 0.2,
            min_interval_secs: 6,
            timeout_secs: 35,
            max_retries: 2,
            providers: BTreeMap::new(),
        }
    }
}

impl AiConfig {
    fn validate(&self) -> Result<()> {
        if self.providers.is_empty() {
            return Ok(());
        }
        if !self.providers.contains_key(&self.default_provider) {
            bail!(
                "ai.default_provider \"{}\" is not one of [ai.providers]",
                self.default_provider
            );
        }
        if !(1..=100).contains(&self.history_messages) {
            bail!("ai.history_messages must be between 1 and 100");
        }
        if !(0.0..=1.0).contains(&self.auto_reply_chance) {
            bail!("ai.auto_reply_chance must be between 0 and 1");
        }
        if self.timeout_secs == 0 {
            bail!("ai.timeout_secs must be at least 1");
        }
        for (name, provider) in &self.providers {
            if provider.api_key_env.is_none() && provider.kind != ProviderKind::Openai {
                bail!("ai.providers.{name}.api_key_env is required for this kind");
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderConfig {
    pub kind: ProviderKind,
    pub model: String,
    /// Tried in order when the model does not exist or keeps failing.
    #[serde(default)]
    pub fallback_models: Vec<String>,
    /// Environment variable with the API key (the key itself never goes into the config).
    /// Optional for `openai` (local servers like Ollama need none).
    pub api_key_env: Option<String>,
    /// API base URL, e.g. `http://localhost:11434/v1` for Ollama; the provider's own by default.
    pub base_url: Option<String>,
    /// Not sent when unset (the model's default).
    pub temperature: Option<f32>,
    #[serde(default = "default_max_output_tokens")]
    pub max_output_tokens: u32,
}

fn default_max_output_tokens() -> u32 {
    500
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Gemini,
    Anthropic,
    /// OpenAI chat completions API, also OpenRouter, Ollama, llama.cpp, …
    Openai,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DatabaseConfig {
    /// SQLite database file; created (with its directory) on first start.
    pub path: PathBuf,
    /// Directory for `/admin bot backup` snapshots.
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
        config.ai.validate()?;
        if config.music.max_queue == 0 {
            bail!("music.max_queue must be at least 1");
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
    fn ai_config() {
        let config = Config::parse(
            r#"
            [ai]
            default_provider = "local"

            [ai.providers.local]
            kind = "openai"
            model = "llama"
            base_url = "http://localhost:11434/v1"
            "#,
        )
        .unwrap();
        let provider = &config.ai.providers["local"];
        assert_eq!(provider.kind, ProviderKind::Openai);
        assert_eq!(provider.max_output_tokens, 500);
        assert_eq!(provider.temperature, None);
        assert_eq!(config.ai.history_messages, 50);

        // Unknown default provider, missing API key, out-of-range history.
        assert!(Config::parse("[ai.providers.a]\nkind = \"openai\"\nmodel = \"m\"").is_err());
        assert!(
            Config::parse(
                "[ai]\ndefault_provider = \"g\"\n[ai.providers.g]\nkind = \"gemini\"\nmodel = \"m\""
            )
            .is_err()
        );
        assert!(
            Config::parse(
                "[ai]\ndefault_provider = \"a\"\nhistory_messages = 0\n[ai.providers.a]\nkind = \"openai\"\nmodel = \"m\""
            )
            .is_err()
        );
    }

    #[test]
    fn music_config() {
        let config = Config::parse("[music]\nyt_dlp_args = [\"-4\"]").unwrap();
        assert_eq!(config.music.yt_dlp, "yt-dlp");
        assert_eq!(config.music.yt_dlp_args, ["-4"]);
        assert_eq!(config.music.idle_disconnect_secs, 600);
        assert!(Config::parse("[music]\nmax_queue = 0").is_err());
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
