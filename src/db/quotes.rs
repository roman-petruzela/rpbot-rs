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

/// A random quote of the guild as `(text, author)`, or `None` when there are none.
pub async fn random(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
) -> sqlx::Result<Option<(String, String)>> {
    let row = sqlx::query!(
        "SELECT text, author FROM quotes WHERE guild_id = ? ORDER BY RANDOM() LIMIT 1",
        guild_id,
    )
    .fetch_optional(executor)
    .await?;
    Ok(row.map(|row| (row.text, row.author)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[tokio::test]
    async fn random_is_per_guild() {
        let pool = test_pool().await;
        assert_eq!(random(&pool, 1).await.unwrap(), None);
        assert!(add(&pool, 1, "q", "a", Some(5)).await.unwrap());
        assert!(!add(&pool, 1, "q", "a", Some(6)).await.unwrap());
        assert_eq!(
            random(&pool, 1).await.unwrap(),
            Some(("q".to_owned(), "a".to_owned()))
        );
        assert_eq!(random(&pool, 2).await.unwrap(), None);
    }
}
