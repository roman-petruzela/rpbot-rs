//! Discord side of AI chat: where AI may answer and the channel history as the model sees it.

use poise::serenity_prelude::{
    self as serenity, ChannelId, ContentSafeOptions, GetMessages, Message, MessageId,
};

use sqlx::SqlitePool;

use super::Ai;
use super::prompt::Line;
use crate::db;

/// Sent when the model returns no text (e.g. blocked by its safety filters).
pub const EMPTY_ANSWER: &str = "Nepodařilo se vygenerovat odpověď.";

/// Earlier messages of the channel, oldest first, limited by `history_messages` and
/// `history_hours`. `before`: the message being answered, which is not part of the history.
pub async fn history(
    ctx: &serenity::Context,
    channel: ChannelId,
    before: Option<MessageId>,
    ai: &Ai,
) -> serenity::Result<Vec<Line>> {
    let mut request = GetMessages::new().limit(ai.config.history_messages);
    if let Some(id) = before {
        request = request.before(id);
    }
    let messages = channel.messages(ctx, request).await?;
    let since =
        serenity::Timestamp::now().unix_timestamp() - i64::from(ai.config.history_hours) * 60 * 60;
    Ok(messages
        .iter()
        .rev()
        .filter(|message| message.timestamp.unix_timestamp() >= since)
        .filter_map(|message| {
            let text = readable(ctx, message, &message.content);
            (!text.is_empty()).then(|| Line {
                author: author_name(message),
                text,
            })
        })
        .collect())
}

/// `text` of `message` with mentions replaced by names (`@Pepa`, `#obecné`).
pub fn readable(ctx: &serenity::Context, message: &Message, text: &str) -> String {
    serenity::content_safe(
        &ctx.cache,
        text,
        &ContentSafeOptions::default(),
        &message.mentions,
    )
    .trim()
    .to_owned()
}

/// Server nickname when Discord sent it with the message, otherwise the user's display name.
pub fn author_name(message: &Message) -> String {
    message
        .member
        .as_ref()
        .and_then(|member| member.nick.clone())
        .unwrap_or_else(|| message.author.display_name().to_owned())
}

/// What AI may do in a channel.
#[derive(Debug, PartialEq)]
pub enum Access {
    /// AI is turned off in the guild.
    Off,
    /// The guild has AI channels and this is not one of them.
    OtherChannel,
    /// AI answers here; `auto_reply`: also unprompted.
    Allowed { auto_reply: bool },
}

pub async fn access(pool: &SqlitePool, guild_id: i64, channel_id: i64) -> sqlx::Result<Access> {
    if !db::ai::enabled(pool, guild_id).await? {
        return Ok(Access::Off);
    }
    Ok(channel_access(
        &db::ai::channels(pool, guild_id).await?,
        channel_id,
    ))
}

fn channel_access(channels: &[(i64, bool)], channel_id: i64) -> Access {
    if channels.is_empty() {
        return Access::Allowed { auto_reply: false };
    }
    match channels.iter().find(|(id, _)| *id == channel_id) {
        Some(&(_, auto_reply)) => Access::Allowed { auto_reply },
        None => Access::OtherChannel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_list_decides_access() {
        assert_eq!(
            channel_access(&[], 1),
            Access::Allowed { auto_reply: false }
        );
        let channels = [(1, true), (2, false)];
        assert_eq!(
            channel_access(&channels, 1),
            Access::Allowed { auto_reply: true }
        );
        assert_eq!(
            channel_access(&channels, 2),
            Access::Allowed { auto_reply: false }
        );
        assert_eq!(channel_access(&channels, 3), Access::OtherChannel);
    }
}
