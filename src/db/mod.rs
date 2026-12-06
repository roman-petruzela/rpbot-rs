//! SQLite database: connection pool, migrations and repositories.
//!
//! This module is the only place with SQL. Commands call the repository
//! functions instead of writing queries themselves.

pub mod ai;
pub mod channels;
pub mod eight_ball;
pub mod log_channels;
pub mod music;
pub mod quotes;
pub mod settings;
pub mod voice_rooms;

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

use crate::config::DatabaseConfig;

/// Opens (or creates) the database, applies pending migrations and returns the pool.
pub async fn connect(config: &DatabaseConfig) -> Result<SqlitePool> {
    if let Some(dir) = config
        .path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
    {
        tokio::fs::create_dir_all(dir)
            .await
            .with_context(|| format!("cannot create database directory {}", dir.display()))?;
    }

    let options = SqliteConnectOptions::new()
        .filename(&config.path)
        .create_if_missing(true)
        // WAL: readers do not block the writer, and a crash cannot corrupt the database.
        .journal_mode(SqliteJournalMode::Wal)
        // Safe with WAL; only the last transactions may be lost on power loss, not consistency.
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .with_context(|| format!("cannot open database {}", config.path.display()))?;

    sqlx::migrate!()
        .run(&pool)
        .await
        .context("cannot apply database migrations")?;
    tracing::info!(path = %config.path.display(), "database ready");
    Ok(pool)
}

/// Writes a consistent snapshot of the database into `dir` and returns its path and size in bytes.
///
/// `VACUUM INTO` runs inside SQLite, so the bot keeps working and the copy never sees a
/// half-written transaction (unlike copying the file, which would also miss the WAL).
pub async fn backup(pool: &SqlitePool, dir: &Path) -> Result<(PathBuf, u64)> {
    tokio::fs::create_dir_all(dir)
        .await
        .with_context(|| format!("cannot create backup directory {}", dir.display()))?;
    let name = chrono::Local::now()
        .format("rpbot-%Y%m%d-%H%M%S.db")
        .to_string();
    let path = dir.join(name);
    let target = path
        .to_str()
        .with_context(|| format!("backup path {} is not valid UTF-8", path.display()))?;

    sqlx::query!("VACUUM INTO ?", target)
        .execute(pool)
        .await
        .with_context(|| format!("cannot write backup {}", path.display()))?;
    let size = tokio::fs::metadata(&path).await?.len();
    tracing::info!(path = %path.display(), size, "database backup created");
    Ok((path, size))
}

/// In-memory database with the real schema for repository tests.
/// One connection only: every in-memory connection has its own database.
#[cfg(test)]
pub async fn test_pool() -> SqlitePool {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&pool).await.unwrap();
    pool
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config(name: &str) -> (PathBuf, DatabaseConfig) {
        let dir = std::env::temp_dir().join(format!("rpbot-test-{name}-{}", std::process::id()));
        let config = DatabaseConfig {
            path: dir.join("nested/test.db"),
            backup_dir: dir.join("backups"),
        };
        (dir, config)
    }

    #[tokio::test]
    async fn connect_creates_database_in_wal_mode() {
        let (dir, config) = test_config("connect");
        let pool = connect(&config).await.unwrap();
        let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&pool)
            .await
            .unwrap();
        let tables: i64 =
            sqlx::query_scalar("SELECT count(*) FROM sqlite_master WHERE name = 'quotes'")
                .fetch_one(&pool)
                .await
                .unwrap();
        pool.close().await;
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(mode, "wal");
        assert_eq!(tables, 1);
    }

    #[tokio::test]
    async fn backup_creates_readable_copy() {
        let (dir, config) = test_config("backup");
        let pool = connect(&config).await.unwrap();
        let (path, size) = backup(&pool, &config.backup_dir).await.unwrap();
        pool.close().await;

        let copy = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&path))
            .await
            .unwrap();
        let tables: i64 =
            sqlx::query_scalar("SELECT count(*) FROM sqlite_master WHERE name = 'quotes'")
                .fetch_one(&copy)
                .await
                .unwrap();
        copy.close().await;
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(size > 0);
        assert_eq!(tables, 1);
    }
}
