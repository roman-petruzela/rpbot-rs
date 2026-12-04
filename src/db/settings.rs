//! Per-guild settings (`guild_settings`).

use sqlx::SqliteExecutor;

/// Settings of one guild; `None` means "not set".
#[derive(Debug, Default, PartialEq)]
pub struct GuildSettings {
    pub log_channel_id: Option<i64>,
    pub auto_role_id: Option<i64>,
    pub voice_trigger_channel_id: Option<i64>,
    pub voice_name_template: Option<String>,
    pub rules_text: Option<String>,
    pub invite_url: Option<String>,
    pub embed_color: Option<i64>,
}

/// Creates the guild's row or fills in the given values; `None` keeps the stored value.
pub async fn merge(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    settings: &GuildSettings,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO guild_settings (guild_id, log_channel_id, auto_role_id,
             voice_trigger_channel_id, voice_name_template, rules_text, invite_url, embed_color)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (guild_id) DO UPDATE SET
             log_channel_id = COALESCE(excluded.log_channel_id, log_channel_id),
             auto_role_id = COALESCE(excluded.auto_role_id, auto_role_id),
             voice_trigger_channel_id =
                 COALESCE(excluded.voice_trigger_channel_id, voice_trigger_channel_id),
             voice_name_template = COALESCE(excluded.voice_name_template, voice_name_template),
             rules_text = COALESCE(excluded.rules_text, rules_text),
             invite_url = COALESCE(excluded.invite_url, invite_url),
             embed_color = COALESCE(excluded.embed_color, embed_color)",
        guild_id,
        settings.log_channel_id,
        settings.auto_role_id,
        settings.voice_trigger_channel_id,
        settings.voice_name_template,
        settings.rules_text,
        settings.invite_url,
        settings.embed_color,
    )
    .execute(executor)
    .await?;
    Ok(())
}

/// The guild's log channel, if one is set.
pub async fn log_channel(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
) -> sqlx::Result<Option<i64>> {
    let channel = sqlx::query_scalar!(
        "SELECT log_channel_id FROM guild_settings WHERE guild_id = ?",
        guild_id,
    )
    .fetch_optional(executor)
    .await?;
    Ok(channel.flatten())
}

/// `(guild_id, log_channel_id)` of every guild with a log channel.
pub async fn log_channels(executor: impl SqliteExecutor<'_>) -> sqlx::Result<Vec<(i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT guild_id, log_channel_id AS "log_channel_id!"
           FROM guild_settings WHERE log_channel_id IS NOT NULL"#
    )
    .fetch_all(executor)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.guild_id, row.log_channel_id))
        .collect())
}

/// Unsets the log channel, but only if it is still `channel_id` (it may have been changed meanwhile).
pub async fn clear_log_channel(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    channel_id: i64,
) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE guild_settings SET log_channel_id = NULL WHERE guild_id = ? AND log_channel_id = ?",
        guild_id,
        channel_id,
    )
    .execute(executor)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::SqlitePool;
    use sqlx::sqlite::SqlitePoolOptions;

    /// In-memory database with the real schema; one connection, because each has its own memory DB.
    async fn pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn log_channel_roundtrip() {
        let pool = pool().await;
        assert_eq!(log_channel(&pool, 1).await.unwrap(), None);

        let settings = GuildSettings {
            log_channel_id: Some(10),
            ..Default::default()
        };
        merge(&pool, 1, &settings).await.unwrap();
        merge(&pool, 2, &GuildSettings::default()).await.unwrap();
        assert_eq!(log_channel(&pool, 1).await.unwrap(), Some(10));
        assert_eq!(log_channels(&pool).await.unwrap(), vec![(1, 10)]);

        // A stale channel id must not clear a newer setting.
        clear_log_channel(&pool, 1, 99).await.unwrap();
        assert_eq!(log_channel(&pool, 1).await.unwrap(), Some(10));
        clear_log_channel(&pool, 1, 10).await.unwrap();
        assert_eq!(log_channel(&pool, 1).await.unwrap(), None);
    }
}
