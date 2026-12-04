//! Quotes per guild (`quotes`).

use sqlx::SqliteExecutor;

/// Stores a quote; returns `false` when the same quote by the same author already exists.
pub async fn add(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    text: &str,
    author: &str,
    added_by: Option<i64>,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "INSERT INTO quotes (guild_id, text, author, added_by) VALUES (?, ?, ?, ?)
         ON CONFLICT DO NOTHING",
        guild_id,
        text,
        author,
        added_by,
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected() == 1)
}
