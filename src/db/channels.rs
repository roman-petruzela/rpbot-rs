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

/// Disallows a channel; returns `false` when it was not allowed.
pub async fn remove(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    channel_id: i64,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM allowed_channels WHERE guild_id = ? AND channel_id = ?",
        guild_id,
        channel_id,
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Allowed channels of a guild; empty means commands work everywhere.
pub async fn list(executor: impl SqliteExecutor<'_>, guild_id: i64) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        "SELECT channel_id FROM allowed_channels WHERE guild_id = ? ORDER BY channel_id",
        guild_id,
    )
    .fetch_all(executor)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[tokio::test]
    async fn add_list_remove() {
        let pool = test_pool().await;

        assert!(add(&pool, 1, 20).await.unwrap());
        assert!(add(&pool, 1, 10).await.unwrap());
        assert!(!add(&pool, 1, 10).await.unwrap());
        assert!(add(&pool, 2, 30).await.unwrap());
        assert_eq!(list(&pool, 1).await.unwrap(), vec![10, 20]);

        assert!(remove(&pool, 1, 10).await.unwrap());
        assert!(!remove(&pool, 1, 10).await.unwrap());
        assert_eq!(list(&pool, 1).await.unwrap(), vec![20]);
        assert_eq!(list(&pool, 3).await.unwrap(), Vec::<i64>::new());
    }
}
