//! Temporary voice rooms created by the bot (`temp_voice_channels`).

use sqlx::SqliteExecutor;

/// Remembers a new room.
pub async fn add(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    channel_id: i64,
    owner_id: i64,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO temp_voice_channels (channel_id, guild_id, owner_id) VALUES (?, ?, ?)",
        channel_id,
        guild_id,
        owner_id,
    )
    .execute(executor)
    .await?;
    Ok(())
}

/// Forgets a room; returns `false` when it was not a temporary room.
pub async fn remove(executor: impl SqliteExecutor<'_>, channel_id: i64) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM temp_voice_channels WHERE channel_id = ?",
        channel_id
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Owner of the room, or `None` when the channel is not a temporary room.
pub async fn owner(
    executor: impl SqliteExecutor<'_>,
    channel_id: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar!(
        "SELECT owner_id FROM temp_voice_channels WHERE channel_id = ?",
        channel_id
    )
    .fetch_optional(executor)
    .await
}

/// Channel ids of all of the guild's rooms.
pub async fn list(executor: impl SqliteExecutor<'_>, guild_id: i64) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        "SELECT channel_id FROM temp_voice_channels WHERE guild_id = ? ORDER BY channel_id",
        guild_id
    )
    .fetch_all(executor)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[tokio::test]
    async fn add_owner_list_remove() {
        let pool = test_pool().await;
        add(&pool, 1, 20, 7).await.unwrap();
        add(&pool, 1, 10, 8).await.unwrap();
        add(&pool, 2, 30, 9).await.unwrap();
        assert_eq!(owner(&pool, 20).await.unwrap(), Some(7));
        assert_eq!(owner(&pool, 99).await.unwrap(), None);
        assert_eq!(list(&pool, 1).await.unwrap(), vec![10, 20]);

        assert!(remove(&pool, 20).await.unwrap());
        assert!(!remove(&pool, 20).await.unwrap());
        assert_eq!(list(&pool, 1).await.unwrap(), vec![10]);
    }
}
