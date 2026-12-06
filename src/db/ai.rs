//! AI settings: per-guild switch (`guild_settings.ai_enabled`), AI channels (`ai_channels`)
//! and the active provider of the whole bot (`bot_settings.ai_provider`).

use sqlx::SqliteExecutor;

/// When the bot answers in an AI channel (it always answers a mention or a reply).
#[derive(Clone, Copy, Debug, PartialEq, Eq, poise::ChoiceParameter)]
pub enum ReplyMode {
    #[name = "Jen na zmínku"]
    #[name_localized("en-US", "Only when mentioned")]
    #[name_localized("en-GB", "Only when mentioned")]
    Mention = 0,
    #[name = "Občas i bez zmínky"]
    #[name_localized("en-US", "Sometimes without a mention")]
    #[name_localized("en-GB", "Sometimes without a mention")]
    Sometimes = 1,
    #[name = "Na každou zprávu"]
    #[name_localized("en-US", "Every message")]
    #[name_localized("en-GB", "Every message")]
    Always = 2,
}

impl ReplyMode {
    fn from_db(value: i64) -> Self {
        match value {
            1 => Self::Sometimes,
            2 => Self::Always,
            _ => Self::Mention,
        }
    }
}

/// Whether AI is turned on in the guild (off by default).
pub async fn enabled(executor: impl SqliteExecutor<'_>, guild_id: i64) -> sqlx::Result<bool> {
    let enabled = sqlx::query_scalar!(
        r#"SELECT ai_enabled AS "ai_enabled: bool" FROM guild_settings WHERE guild_id = ?"#,
        guild_id,
    )
    .fetch_optional(executor)
    .await?;
    Ok(enabled.unwrap_or(false))
}

pub async fn set_enabled(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    enabled: bool,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO guild_settings (guild_id, ai_enabled) VALUES (?, ?)
         ON CONFLICT (guild_id) DO UPDATE SET ai_enabled = excluded.ai_enabled",
        guild_id,
        enabled,
    )
    .execute(executor)
    .await?;
    Ok(())
}

/// `(channel_id, reply_mode)` of the guild's AI channels; empty means every channel.
pub async fn channels(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
) -> sqlx::Result<Vec<(i64, ReplyMode)>> {
    let rows = sqlx::query!(
        "SELECT channel_id, reply_mode
           FROM ai_channels WHERE guild_id = ? ORDER BY channel_id",
        guild_id,
    )
    .fetch_all(executor)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.channel_id, ReplyMode::from_db(row.reply_mode)))
        .collect())
}

/// Adds an AI channel, or changes its reply mode when it is already there.
pub async fn set_channel(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    channel_id: i64,
    mode: ReplyMode,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO ai_channels (guild_id, channel_id, reply_mode) VALUES (?, ?, ?)
         ON CONFLICT DO UPDATE SET reply_mode = excluded.reply_mode",
        guild_id,
        channel_id,
        mode as i64,
    )
    .execute(executor)
    .await?;
    Ok(())
}

/// Removes an AI channel; returns `false` when it was not in the list.
pub async fn remove_channel(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    channel_id: i64,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM ai_channels WHERE guild_id = ? AND channel_id = ?",
        guild_id,
        channel_id,
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Provider chosen with `/admin bot provider`, if any.
pub async fn provider(executor: impl SqliteExecutor<'_>) -> sqlx::Result<Option<String>> {
    let provider = sqlx::query_scalar!("SELECT ai_provider FROM bot_settings WHERE id = 1")
        .fetch_optional(executor)
        .await?;
    Ok(provider.flatten())
}

pub async fn set_provider(executor: impl SqliteExecutor<'_>, name: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO bot_settings (id, ai_provider) VALUES (1, ?)
         ON CONFLICT (id) DO UPDATE SET ai_provider = excluded.ai_provider",
        name,
    )
    .execute(executor)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::settings::{self, GuildSettings};
    use crate::db::test_pool;

    #[tokio::test]
    async fn switch_keeps_other_settings() {
        let pool = test_pool().await;
        assert!(!enabled(&pool, 1).await.unwrap());

        let log = GuildSettings {
            log_channel_id: Some(10),
            ..Default::default()
        };
        settings::merge(&pool, 1, &log).await.unwrap();
        set_enabled(&pool, 1, true).await.unwrap();
        assert!(enabled(&pool, 1).await.unwrap());
        assert!(!enabled(&pool, 2).await.unwrap());
        assert_eq!(settings::log_channel(&pool, 1).await.unwrap(), Some(10));

        set_enabled(&pool, 1, false).await.unwrap();
        assert!(!enabled(&pool, 1).await.unwrap());
    }

    #[tokio::test]
    async fn channels_roundtrip() {
        let pool = test_pool().await;
        set_channel(&pool, 1, 20, ReplyMode::Mention).await.unwrap();
        set_channel(&pool, 1, 10, ReplyMode::Sometimes)
            .await
            .unwrap();
        set_channel(&pool, 1, 20, ReplyMode::Always).await.unwrap();
        set_channel(&pool, 2, 30, ReplyMode::Mention).await.unwrap();
        assert_eq!(
            channels(&pool, 1).await.unwrap(),
            vec![(10, ReplyMode::Sometimes), (20, ReplyMode::Always)]
        );

        assert!(remove_channel(&pool, 1, 10).await.unwrap());
        assert!(!remove_channel(&pool, 1, 10).await.unwrap());
        assert_eq!(
            channels(&pool, 1).await.unwrap(),
            vec![(20, ReplyMode::Always)]
        );
    }

    #[tokio::test]
    async fn provider_roundtrip() {
        let pool = test_pool().await;
        assert_eq!(provider(&pool).await.unwrap(), None);
        set_provider(&pool, "gemini").await.unwrap();
        set_provider(&pool, "claude").await.unwrap();
        assert_eq!(provider(&pool).await.unwrap().as_deref(), Some("claude"));
    }
}
