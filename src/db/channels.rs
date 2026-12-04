//! Channel allowlist per guild (`allowed_channels`).

use sqlx::SqliteExecutor;

/// Allows a channel; returns `false` when it was already allowed.
pub async fn add(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    channel_id: i64,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "INSERT INTO allowed_channels (guild_id, channel_id) VALUES (?, ?)
         ON CONFLICT DO NOTHING",
        guild_id,
        channel_id,
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected() == 1)
}
