//! SQLite database: connection pool, migrations and repositories.
//!
//! This module is the only place with SQL. Commands call the repository
//! functions instead of writing queries themselves.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn connect_creates_database_in_wal_mode() {
        let dir = std::env::temp_dir().join(format!("rpbot-test-{}", std::process::id()));
        let config = DatabaseConfig {
            path: dir.join("nested/test.db"),
        };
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
}
