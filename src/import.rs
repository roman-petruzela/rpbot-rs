//! One-time import of data from the Python bot:
//! `rpbot import-legacy --guild <ID> --from <DIR>`.
//!
//! Reads `config.json`, `content.json`, `sources/text/quotes.txt` and `sources/text/8ball.txt`
//! from the old bot's directory and writes them in a single transaction. Running it again
//! adds nothing new, so a failed or repeated import is harmless.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};

use crate::db::{self, settings::GuildSettings};

const USAGE: &str = "usage: rpbot [import-legacy --guild <GUILD_ID> --from <PYTHON_BOT_DIR>]";

#[derive(Debug, PartialEq)]
pub struct ImportArgs {
    pub guild_id: i64,
    pub dir: PathBuf,
}

/// Parses command line arguments (without the program name).
/// `None` means no subcommand: run the bot.
pub fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Option<ImportArgs>> {
    match args.next().as_deref() {
        None => return Ok(None),
        Some("import-legacy") => {}
        Some(other) => bail!("unknown command `{other}`\n{USAGE}"),
    }
    let (mut guild_id, mut dir) = (None, None);
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("missing value for {flag}\n{USAGE}"))?;
        match flag.as_str() {
            "--guild" => guild_id = Some(parse_id(&value).context("invalid --guild")?),
            "--from" => dir = Some(PathBuf::from(value)),
            _ => bail!("unknown option `{flag}`\n{USAGE}"),
        }
    }
    match (guild_id, dir) {
        (Some(guild_id), Some(dir)) => Ok(Some(ImportArgs { guild_id, dir })),
        _ => bail!("both --guild and --from are required\n{USAGE}"),
    }
}

/// Everything read from the Python bot, already converted to the new formats.
#[derive(Debug, Default)]
struct LegacyData {
    settings: GuildSettings,
    channels: Vec<i64>,
    quotes: Vec<(String, String)>,
    answers: Vec<String>,
}

/// New rows per table; the rest already existed.
#[derive(Debug, Default, PartialEq)]
struct Summary {
    channels: usize,
    quotes: usize,
    answers: usize,
}

pub async fn run(pool: &SqlitePool, args: &ImportArgs) -> Result<()> {
    tracing::info!(guild_id = args.guild_id, dir = %args.dir.display(), "importing legacy data");
    let data = load(&args.dir).await?;
    let mut tx = pool.begin().await?;
    let summary = apply(&mut tx, args.guild_id, &data).await?;
    tx.commit().await?;
    tracing::info!(
        "import done: channels {}/{}, quotes {}/{}, 8ball answers {}/{} (new/total)",
        summary.channels,
        data.channels.len(),
        summary.quotes,
        data.quotes.len(),
        summary.answers,
        data.answers.len(),
    );
    Ok(())
}

async fn load(dir: &Path) -> Result<LegacyData> {
    let mut data = LegacyData::default();
    if let Some(json) = read_optional(&dir.join("config.json")).await? {
        parse_config(&json, &mut data).context("invalid config.json")?;
    }
    if let Some(json) = read_optional(&dir.join("content.json")).await? {
        parse_content(&json, &mut data.settings).context("invalid content.json")?;
    }
    let text_dir = dir.join("sources/text");
    if let Some(text) = read_optional(&text_dir.join("quotes.txt")).await? {
        data.quotes = parse_quotes(&text);
    }
    if let Some(text) = read_optional(&text_dir.join("8ball.txt")).await? {
        data.answers = lines(&text).map(str::to_owned).collect();
    }
    Ok(data)
}

/// A missing file is skipped (the old bot may never have created it), other errors are fatal.
async fn read_optional(path: &Path) -> Result<Option<String>> {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            tracing::warn!(path = %path.display(), "file not found, skipping");
            Ok(None)
        }
        Err(err) => Err(err).with_context(|| format!("cannot read {}", path.display())),
    }
}

async fn apply(conn: &mut SqliteConnection, guild_id: i64, data: &LegacyData) -> Result<Summary> {
    let mut summary = Summary::default();
    db::settings::merge(&mut *conn, guild_id, &data.settings).await?;
    for &channel_id in &data.channels {
        summary.channels += usize::from(db::channels::add(&mut *conn, guild_id, channel_id).await?);
    }
    for (text, author) in &data.quotes {
        summary.quotes +=
            usize::from(db::quotes::add(&mut *conn, guild_id, text, author, None).await?);
    }
    for answer in &data.answers {
        summary.answers += usize::from(db::eight_ball::add(&mut *conn, answer).await?);
    }
    Ok(summary)
}

fn parse_config(json: &str, data: &mut LegacyData) -> Result<()> {
    let config: Value = serde_json::from_str(json)?;
    let settings = &mut data.settings;
    settings.log_channel_id = optional_id(&config["log_channel_id"]).context("log_channel_id")?;
    settings.auto_role_id = optional_id(&config["auto_role_id"]).context("auto_role_id")?;
    settings.voice_trigger_channel_id =
        optional_id(&config["voice_trigger_id"]).context("voice_trigger_id")?;
    // shortcut: only the placeholder the old config uses is converted; others stay as they are.
    settings.voice_name_template = optional_text(&config["voice_default_name"])
        .map(|template| template.replace("{member.display_name}", "{name}"));
    // The Python bot accepted a single ID as well as a list.
    data.channels = match &config["allowed_channels"] {
        Value::Array(items) => items.iter().map(id).collect::<Result<_>>(),
        Value::Null => Ok(Vec::new()),
        single => id(single).map(|id| vec![id]),
    }
    .context("allowed_channels")?;
    Ok(())
}

fn parse_content(json: &str, settings: &mut GuildSettings) -> Result<()> {
    let content: Value = serde_json::from_str(json)?;
    settings.rules_text = optional_text(&content["rules_text"]);
    settings.invite_url = optional_text(&content["invite_url"]);
    settings.embed_color = optional_text(&content["embed_color"])
        .map(|color| parse_color(&color))
        .transpose()
        .context("embed_color")?;
    Ok(())
}

/// `text - author` per line; a line without ` - ` is a quote with an unknown author.
fn parse_quotes(text: &str) -> Vec<(String, String)> {
    lines(text)
        .map(|line| match line.split_once(" - ") {
            Some((quote, author)) => (quote.trim().to_owned(), author.trim().to_owned()),
            None => (line.to_owned(), String::new()),
        })
        .collect()
}

/// Trimmed non-empty lines (the old files have CRLF line endings).
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|line| !line.is_empty())
}

/// String with surrounding whitespace removed; empty or missing means not set.
fn optional_text(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Discord ID stored as a number or a string; `null` and `""` mean not set.
fn optional_id(value: &Value) -> Result<Option<i64>> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) if text.trim().is_empty() => Ok(None),
        other => id(other).map(Some),
    }
}

fn id(value: &Value) -> Result<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .filter(|id| *id > 0)
            .with_context(|| format!("invalid Discord ID {number}")),
        Value::String(text) => parse_id(text),
        other => bail!("invalid Discord ID {other}"),
    }
}

fn parse_id(text: &str) -> Result<i64> {
    text.trim()
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .with_context(|| format!("invalid Discord ID `{text}`"))
}

/// `#RRGGBB` → `0xRRGGBB`.
fn parse_color(text: &str) -> Result<i64> {
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() != 6 {
        bail!("expected #RRGGBB, got `{text}`");
    }
    i64::from_str_radix(hex, 16).with_context(|| format!("expected #RRGGBB, got `{text}`"))
}

#[cfg(test)]
mod tests {
    use sqlx::sqlite::SqlitePoolOptions;

    use super::*;

    fn args(list: &[&str]) -> Result<Option<ImportArgs>> {
        parse_args(list.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn command_line() {
        assert_eq!(args(&[]).unwrap(), None);
        assert_eq!(
            args(&["import-legacy", "--from", "../rpbot-py", "--guild", "123"]).unwrap(),
            Some(ImportArgs {
                guild_id: 123,
                dir: "../rpbot-py".into()
            })
        );
        assert!(args(&["import-legacy", "--guild", "123"]).is_err());
        assert!(args(&["import-legacy", "--guild"]).is_err());
        assert!(args(&["import-legacy", "--guild", "abc", "--from", "x"]).is_err());
        assert!(args(&["import-legacy", "--force", "x"]).is_err());
        assert!(args(&["serve"]).is_err());
    }

    #[test]
    fn legacy_config() {
        let mut data = LegacyData::default();
        parse_config(
            r#"{"auto_role_id": "", "log_channel_id": null, "voice_trigger_id": 42,
                "voice_default_name": "voice - {member.display_name}",
                "allowed_channels": [1, "2"], "ai": {}}"#,
            &mut data,
        )
        .unwrap();
        assert_eq!(data.settings.auto_role_id, None);
        assert_eq!(data.settings.log_channel_id, None);
        assert_eq!(data.settings.voice_trigger_channel_id, Some(42));
        assert_eq!(
            data.settings.voice_name_template.as_deref(),
            Some("voice - {name}")
        );
        assert_eq!(data.channels, [1, 2]);

        parse_config(r#"{"allowed_channels": 7}"#, &mut data).unwrap();
        assert_eq!(data.channels, [7]);
        assert!(parse_config(r#"{"auto_role_id": "abc"}"#, &mut data).is_err());
        assert!(parse_config(r#"{"allowed_channels": [-1]}"#, &mut data).is_err());
        assert!(parse_config("not json", &mut data).is_err());
    }

    #[test]
    fn legacy_content() {
        let mut settings = GuildSettings::default();
        parse_content(
            r##"{"rules_text": "", "invite_url": " ", "embed_color": "#474851"}"##,
            &mut settings,
        )
        .unwrap();
        assert_eq!(settings.rules_text, None);
        assert_eq!(settings.invite_url, None);
        assert_eq!(settings.embed_color, Some(0x474851));
        assert!(parse_content(r##"{"embed_color": "#12"}"##, &mut settings).is_err());
        assert!(parse_content(r##"{"embed_color": "#gggggg"}"##, &mut settings).is_err());
    }

    #[test]
    fn quotes_and_answers() {
        assert_eq!(
            parse_quotes("Ahoj - Pepa\r\n\r\n  bez autora \r\na - b - c\n"),
            [
                ("Ahoj".to_owned(), "Pepa".to_owned()),
                ("bez autora".to_owned(), String::new()),
                ("a".to_owned(), "b - c".to_owned()),
            ]
        );
        assert_eq!(
            lines("Ano\r\n\r\n Ne \r\n").collect::<Vec<_>>(),
            ["Ano", "Ne"]
        );
    }

    #[tokio::test]
    async fn apply_is_idempotent_and_keeps_existing_settings() {
        // One connection: every connection to `sqlite::memory:` is a separate database.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        let mut data = LegacyData {
            settings: GuildSettings {
                log_channel_id: Some(5),
                ..Default::default()
            },
            channels: vec![1, 2],
            quotes: vec![("q".into(), "a".into())],
            answers: vec!["Ano".into(), "Ne".into()],
        };
        let mut conn = pool.acquire().await.unwrap();

        let first = apply(&mut conn, 9, &data).await.unwrap();
        assert_eq!(
            first,
            Summary {
                channels: 2,
                quotes: 1,
                answers: 2
            }
        );

        data.settings.log_channel_id = None;
        data.settings.auto_role_id = Some(6);
        assert_eq!(
            apply(&mut conn, 9, &data).await.unwrap(),
            Summary::default()
        );

        let row = sqlx::query!(
            "SELECT log_channel_id, auto_role_id FROM guild_settings WHERE guild_id = 9"
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        assert_eq!((row.log_channel_id, row.auto_role_id), (Some(5), Some(6)));
    }
}
