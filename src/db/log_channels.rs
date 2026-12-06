//! Log channels by kind of event (`log_channels`); the general one is in `settings`.

use sqlx::SqliteExecutor;

use crate::i18n::{Lang, t};

/// What a log channel receives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, poise::ChoiceParameter)]
pub enum LogKind {
    #[name = "Členové"]
    #[name_localized("en-US", "Members")]
    #[name_localized("en-GB", "Members")]
    Members,
    #[name = "Zprávy"]
    #[name_localized("en-US", "Messages")]
    #[name_localized("en-GB", "Messages")]
    Messages,
    #[name = "Voice"]
    Voice,
    #[name = "Role"]
    #[name_localized("en-US", "Roles")]
    #[name_localized("en-GB", "Roles")]
    Roles,
    #[name = "Příkazy"]
    #[name_localized("en-US", "Commands")]
    #[name_localized("en-GB", "Commands")]
    Commands,
    #[name = "Chyby"]
    #[name_localized("en-US", "Errors")]
    #[name_localized("en-GB", "Errors")]
    Errors,
}

impl LogKind {
    /// Value stored in the database.
    pub fn code(self) -> &'static str {
        match self {
            Self::Members => "members",
            Self::Messages => "messages",
            Self::Voice => "voice",
            Self::Roles => "roles",
            Self::Commands => "commands",
            Self::Errors => "errors",
        }
    }

    /// Name for replies, in the guild's language.
    pub fn label(self, lang: Lang) -> String {
        match self {
            Self::Members => t!(lang, "log.kind.members"),
            Self::Messages => t!(lang, "log.kind.messages"),
            Self::Voice => t!(lang, "log.kind.voice"),
            Self::Roles => t!(lang, "log.kind.roles"),
            Self::Commands => t!(lang, "log.kind.commands"),
            Self::Errors => t!(lang, "log.kind.errors"),
        }
    }
}

/// Sets the channel for `kind`, replacing the previous one.
pub async fn set(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    kind: LogKind,
    channel_id: i64,
) -> sqlx::Result<()> {
    let kind = kind.code();
    sqlx::query!(
        "INSERT INTO log_channels (guild_id, kind, channel_id) VALUES (?, ?, ?)
         ON CONFLICT (guild_id, kind) DO UPDATE SET channel_id = excluded.channel_id",
        guild_id,
        kind,
        channel_id,
    )
    .execute(executor)
    .await?;
    Ok(())
}

/// The channel for `kind`, if the guild has set one.
pub async fn get(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    kind: LogKind,
) -> sqlx::Result<Option<i64>> {
    let kind = kind.code();
    sqlx::query_scalar!(
        "SELECT channel_id FROM log_channels WHERE guild_id = ? AND kind = ?",
        guild_id,
        kind,
    )
    .fetch_optional(executor)
    .await
}

/// Removes the channel for `kind`; events of that kind then go to the general log channel.
pub async fn clear(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    kind: LogKind,
) -> sqlx::Result<()> {
    let kind = kind.code();
    sqlx::query!(
        "DELETE FROM log_channels WHERE guild_id = ? AND kind = ?",
        guild_id,
        kind,
    )
    .execute(executor)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[tokio::test]
    async fn kinds_are_independent() {
        let pool = test_pool().await;
        set(&pool, 1, LogKind::Voice, 10).await.unwrap();
        set(&pool, 1, LogKind::Roles, 20).await.unwrap();
        set(&pool, 1, LogKind::Voice, 11).await.unwrap();
        assert_eq!(get(&pool, 1, LogKind::Voice).await.unwrap(), Some(11));
        assert_eq!(get(&pool, 1, LogKind::Roles).await.unwrap(), Some(20));
        assert_eq!(get(&pool, 2, LogKind::Voice).await.unwrap(), None);
        clear(&pool, 1, LogKind::Voice).await.unwrap();
        assert_eq!(get(&pool, 1, LogKind::Voice).await.unwrap(), None);
        assert_eq!(get(&pool, 1, LogKind::Roles).await.unwrap(), Some(20));
    }
}
