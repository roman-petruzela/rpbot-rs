//! Discord side of AI chat: the channel history as the model sees it.

use poise::serenity_prelude::{
    self as serenity, ChannelId, ContentSafeOptions, GetMessages, Message, MessageId,
};

use super::Ai;
use super::prompt::Line;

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
