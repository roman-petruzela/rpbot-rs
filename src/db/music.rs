//! Music queue (`music_queue`) and voice sessions (`music_sessions`).

use sqlx::SqliteExecutor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: i64,
    pub source: String,
    pub title: String,
    pub requested_by: i64,
}

/// Appends a track; returns its id.
pub async fn push(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    source: &str,
    title: &str,
    requested_by: i64,
) -> sqlx::Result<i64> {
    let result = sqlx::query!(
        "INSERT INTO music_queue (guild_id, source, title, requested_by) VALUES (?, ?, ?, ?)",
        guild_id,
        source,
        title,
        requested_by,
    )
    .execute(executor)
    .await?;
    Ok(result.last_insert_rowid())
}

/// The whole queue in order; the first track is the one playing.
pub async fn list(executor: impl SqliteExecutor<'_>, guild_id: i64) -> sqlx::Result<Vec<Track>> {
    sqlx::query_as!(
        Track,
        "SELECT id, source, title, requested_by FROM music_queue WHERE guild_id = ? ORDER BY id",
        guild_id
    )
    .fetch_all(executor)
    .await
}

/// The track playing now (or to be played next).
pub async fn head(executor: impl SqliteExecutor<'_>, guild_id: i64) -> sqlx::Result<Option<Track>> {
    sqlx::query_as!(
        Track,
        "SELECT id, source, title, requested_by FROM music_queue
         WHERE guild_id = ? ORDER BY id LIMIT 1",
        guild_id
    )
    .fetch_optional(executor)
    .await
}

pub async fn len(executor: impl SqliteExecutor<'_>, guild_id: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        "SELECT COUNT(*) FROM music_queue WHERE guild_id = ?",
        guild_id
    )
    .fetch_one(executor)
    .await
}

/// Removes a finished or skipped track.
pub async fn remove(executor: impl SqliteExecutor<'_>, id: i64) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM music_queue WHERE id = ?", id)
        .execute(executor)
        .await?;
    Ok(())
}

pub async fn clear(executor: impl SqliteExecutor<'_>, guild_id: i64) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM music_queue WHERE guild_id = ?", guild_id)
        .execute(executor)
        .await?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pub voice_channel_id: i64,
    pub text_channel_id: i64,
}

/// Remembers (or moves) the guild's music session.
pub async fn set_session(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    session: Session,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO music_sessions (guild_id, voice_channel_id, text_channel_id) VALUES (?, ?, ?)
         ON CONFLICT (guild_id) DO UPDATE SET
             voice_channel_id = excluded.voice_channel_id,
             text_channel_id = excluded.text_channel_id",
        guild_id,
        session.voice_channel_id,
        session.text_channel_id,
    )
    .execute(executor)
    .await?;
    Ok(())
}

pub async fn session(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
) -> sqlx::Result<Option<Session>> {
    sqlx::query_as!(
        Session,
        "SELECT voice_channel_id, text_channel_id FROM music_sessions WHERE guild_id = ?",
        guild_id
    )
    .fetch_optional(executor)
    .await
}

pub async fn remove_session(executor: impl SqliteExecutor<'_>, guild_id: i64) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM music_sessions WHERE guild_id = ?", guild_id)
        .execute(executor)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[tokio::test]
    async fn queue_keeps_order() {
        let pool = test_pool().await;
        assert_eq!(head(&pool, 1).await.unwrap(), None);
        let first = push(&pool, 1, "a", "A", 7).await.unwrap();
        push(&pool, 2, "x", "X", 7).await.unwrap();
        push(&pool, 1, "b", "B", 8).await.unwrap();
        assert_eq!(len(&pool, 1).await.unwrap(), 2);
        assert_eq!(head(&pool, 1).await.unwrap().unwrap().title, "A");

        remove(&pool, first).await.unwrap();
        // A new track goes after the remaining ones even though the lowest id was freed.
        push(&pool, 1, "c", "C", 9).await.unwrap();
        let titles: Vec<_> = list(&pool, 1)
            .await
            .unwrap()
            .into_iter()
            .map(|track| track.title)
            .collect();
        assert_eq!(titles, ["B", "C"]);

        clear(&pool, 1).await.unwrap();
        assert_eq!(len(&pool, 1).await.unwrap(), 0);
        assert_eq!(len(&pool, 2).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn session_roundtrip() {
        let pool = test_pool().await;
        assert_eq!(session(&pool, 1).await.unwrap(), None);
        let mut music = Session {
            voice_channel_id: 10,
            text_channel_id: 20,
        };
        set_session(&pool, 1, music).await.unwrap();
        music.voice_channel_id = 11;
        set_session(&pool, 1, music).await.unwrap();
        assert_eq!(session(&pool, 1).await.unwrap(), Some(music));
        remove_session(&pool, 1).await.unwrap();
        assert_eq!(session(&pool, 1).await.unwrap(), None);
    }
}
