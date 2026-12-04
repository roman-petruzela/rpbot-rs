//! 8ball answers shared by all guilds (`eight_ball_answers`).

use sqlx::SqliteExecutor;

/// Stores an answer; returns `false` when it already exists.
pub async fn add(executor: impl SqliteExecutor<'_>, text: &str) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "INSERT INTO eight_ball_answers (text) VALUES (?) ON CONFLICT DO NOTHING",
        text,
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// A random answer, or `None` when there are none.
pub async fn random(executor: impl SqliteExecutor<'_>) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar!("SELECT text FROM eight_ball_answers ORDER BY RANDOM() LIMIT 1")
        .fetch_optional(executor)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[tokio::test]
    async fn defaults_are_seeded() {
        let pool = test_pool().await;
        assert!(random(&pool).await.unwrap().is_some());
        assert!(!add(&pool, "Ano").await.unwrap());
    }
}
