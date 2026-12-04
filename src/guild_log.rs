//! Per-guild Discord log channel: command usage, errors and bot events for the server's admins.
//!
//! Only events that belong to one guild are sent there. Errors of the whole bot (gateway,
//! database) stay in the log file, because the bot may be in several servers.

use std::sync::Arc;

use poise::serenity_prelude as serenity;
use serenity::{ChannelId, CreateAllowedMentions, CreateMessage, GuildId, Http};
use sqlx::SqlitePool;

use crate::bot::{Context, discord_error_code};
use crate::db::settings;

/// Discord's JSON error code for a deleted or unknown channel.
const UNKNOWN_CHANNEL: isize = 10003;
/// Discord's message length limit in characters.
const MAX_MESSAGE_CHARS: usize = 2000;

/// Sends `text` to the log channel of the command's guild in the background.
/// Does nothing outside a guild or without a log channel; failures only go to the log file.
// shortcut: one task per message, no queue; Discord rate limits are handled by serenity.
// Add a bounded queue if spam ever becomes a problem.
pub fn send(ctx: Context<'_>, text: String) {
    let Some(guild_id) = ctx.guild_id() else {
        return;
    };
    send_to(
        ctx.serenity_context().http.clone(),
        ctx.data().pool.clone(),
        guild_id,
        text,
    );
}

/// Like [`send`], for code without a command context (gateway events).
pub fn send_to(http: Arc<Http>, pool: SqlitePool, guild_id: GuildId, text: String) {
    tokio::spawn(async move { post(&http, &pool, guild_id, &text).await });
}

/// Like [`send`], but waits until the message is sent (used right before shutting down).
pub async fn send_now(ctx: Context<'_>, text: &str) {
    if let Some(guild_id) = ctx.guild_id() {
        post(
            &ctx.serenity_context().http,
            &ctx.data().pool,
            guild_id,
            text,
        )
        .await;
    }
}

async fn post(http: &Http, pool: &SqlitePool, guild_id: GuildId, text: &str) {
    match settings::log_channel(pool, guild_id.get() as i64).await {
        Ok(Some(channel)) => deliver(http, pool, guild_id, channel, text).await,
        Ok(None) => {}
        Err(err) => tracing::warn!(%guild_id, "cannot read log channel: {err}"),
    }
}

/// Sends `text` to the log channel of every guild that has one, in the background.
pub fn broadcast(http: Arc<Http>, pool: SqlitePool, text: String) {
    tokio::spawn(async move {
        let channels = match settings::log_channels(&pool).await {
            Ok(channels) => channels,
            Err(err) => {
                tracing::warn!("cannot read log channels: {err}");
                return;
            }
        };
        for (guild_id, channel) in channels {
            deliver(&http, &pool, GuildId::new(guild_id as u64), channel, &text).await;
        }
    });
}

/// Sends one message; forgets the channel when Discord says it no longer exists.
async fn deliver(http: &Http, pool: &SqlitePool, guild_id: GuildId, channel: i64, text: &str) {
    // Mentions render as names but never ping anyone.
    let message = CreateMessage::new()
        .content(truncate(text, MAX_MESSAGE_CHARS))
        .allowed_mentions(CreateAllowedMentions::new());
    let Err(err) = ChannelId::new(channel as u64)
        .send_message(http, message)
        .await
    else {
        return;
    };
    tracing::warn!(%guild_id, channel, "cannot send to log channel: {err}");
    if discord_error_code(&err) == Some(UNKNOWN_CHANNEL) {
        match settings::clear_log_channel(pool, guild_id.get() as i64, channel).await {
            Ok(()) => tracing::info!(%guild_id, channel, "log channel no longer exists, unset"),
            Err(err) => tracing::warn!(%guild_id, "cannot unset log channel: {err}"),
        }
    }
}

/// Cuts `text` to at most `max` characters, marking the cut with `…`.
fn truncate(text: &str, max: usize) -> String {
    match text.char_indices().nth(max.saturating_sub(1)) {
        Some((end, _)) if text[end..].chars().nth(1).is_some() => format!("{}…", &text[..end]),
        _ => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_keeps_short_text_and_cuts_long_text() {
        assert_eq!(truncate("ahoj", 4), "ahoj");
        assert_eq!(truncate("ahoj", 10), "ahoj");
        assert_eq!(truncate("příliš", 4), "pří…");
        assert_eq!(truncate("příliš", 4).chars().count(), 4);
    }
}
