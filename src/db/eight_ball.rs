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
