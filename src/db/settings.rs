//! Per-guild settings (`guild_settings`).

use sqlx::SqliteExecutor;

/// Settings of one guild; `None` means "not set".
#[derive(Debug, Default, PartialEq)]
pub struct GuildSettings {
    pub log_channel_id: Option<i64>,
    pub auto_role_id: Option<i64>,
    pub voice_trigger_channel_id: Option<i64>,
    pub voice_name_template: Option<String>,
}

/// Creates the guild's row or fills in the given values; `None` keeps the stored value.
pub async fn merge(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    settings: &GuildSettings,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO guild_settings (guild_id, log_channel_id, auto_role_id,
             voice_trigger_channel_id, voice_name_template)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (guild_id) DO UPDATE SET
             log_channel_id = COALESCE(excluded.log_channel_id, log_channel_id),
             auto_role_id = COALESCE(excluded.auto_role_id, auto_role_id),
             voice_trigger_channel_id =
                 COALESCE(excluded.voice_trigger_channel_id, voice_trigger_channel_id),
             voice_name_template = COALESCE(excluded.voice_name_template, voice_name_template)",
        guild_id,
        settings.log_channel_id,
        settings.auto_role_id,
        settings.voice_trigger_channel_id,
        settings.voice_name_template,
    )
    .execute(executor)
    .await?;
    Ok(())
}

/// All settings of a guild; every value is `None` when the guild has no row yet.
pub async fn get(executor: impl SqliteExecutor<'_>, guild_id: i64) -> sqlx::Result<GuildSettings> {
    let settings = sqlx::query_as!(
        GuildSettings,
        "SELECT log_channel_id, auto_role_id, voice_trigger_channel_id, voice_name_template
         FROM guild_settings WHERE guild_id = ?",
        guild_id,
    )
    .fetch_optional(executor)
    .await?;
    Ok(settings.unwrap_or_default())
}

/// Unsets the auto-role.
pub async fn clear_auto_role(executor: impl SqliteExecutor<'_>, guild_id: i64) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE guild_settings SET auto_role_id = NULL WHERE guild_id = ?",
        guild_id,
    )
    .execute(executor)
    .await?;
    Ok(())
}

/// Turns temporary voice rooms off (the name template is kept).
pub async fn clear_voice_trigger(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE guild_settings SET voice_trigger_channel_id = NULL WHERE guild_id = ?",
        guild_id,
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

/// Language code ("cs" or "en") chosen with `/language`, if any.
pub async fn language(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
) -> sqlx::Result<Option<String>> {
    let language = sqlx::query_scalar!(
        "SELECT language FROM guild_settings WHERE guild_id = ?",
        guild_id,
    )
    .fetch_optional(executor)
    .await?;
    Ok(language.flatten())
}

pub async fn set_language(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    language: &str,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO guild_settings (guild_id, language) VALUES (?, ?)
         ON CONFLICT (guild_id) DO UPDATE SET language = excluded.language",
        guild_id,
        language,
    )
    .execute(executor)
    .await?;
    Ok(())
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
    use crate::db::test_pool;

    #[tokio::test]
    async fn log_channel_roundtrip() {
        let pool = test_pool().await;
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

    #[tokio::test]
    async fn language_roundtrip() {
        let pool = test_pool().await;
        assert_eq!(language(&pool, 1).await.unwrap(), None);
        set_language(&pool, 1, "en").await.unwrap();
        set_language(&pool, 1, "cs").await.unwrap();
        assert_eq!(language(&pool, 1).await.unwrap().as_deref(), Some("cs"));
        assert_eq!(language(&pool, 2).await.unwrap(), None);
    }

    #[tokio::test]
    async fn get_and_clear_auto_role() {
        let pool = test_pool().await;
        assert_eq!(get(&pool, 1).await.unwrap(), GuildSettings::default());

        let settings = GuildSettings {
            auto_role_id: Some(5),
            voice_name_template: Some("Room {name}".to_owned()),
            ..Default::default()
        };
        merge(&pool, 1, &settings).await.unwrap();
        assert_eq!(get(&pool, 1).await.unwrap(), settings);

        clear_auto_role(&pool, 1).await.unwrap();
        let cleared = get(&pool, 1).await.unwrap();
        assert_eq!(cleared.auto_role_id, None);
        assert_eq!(cleared.voice_name_template, settings.voice_name_template);
    }
}
