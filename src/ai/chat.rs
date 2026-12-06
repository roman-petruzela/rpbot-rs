//! Discord side of AI chat: answering messages, where AI may answer and the channel history
//! as the model sees it.

use anyhow::Result;
use poise::serenity_prelude::{
    self as serenity, ChannelId, ContentSafeOptions, CreateAllowedMentions, CreateMessage,
    GetMessages, Mentionable, Message, MessageId,
};
use sqlx::SqlitePool;

use super::Ai;
use super::prompt::{self, Line};
use crate::bot::Data;
use crate::db;
use crate::db::ai::ReplyMode;
use crate::guild_log::{self, MAX_MESSAGE_CHARS};
use crate::i18n::{self, Lang, t};

/// Answers a message that mentions the bot or replies to it, and with `auto_reply_chance`
/// any message in an auto-reply channel. Failures go to the guild's log channel.
pub async fn message(ctx: &serenity::Context, data: &Data, message: &Message) -> Result<()> {
    let Some(ai) = &data.ai else {
        return Ok(());
    };
    let Some(guild_id) = message.guild_id else {
        return Ok(());
    };
    if message.author.bot || message.content.trim().is_empty() {
        return Ok(());
    }
    let channel = message.channel_id;
    let Access::Allowed { mode } =
        access(&data.pool, guild_id.get() as i64, channel.get() as i64).await?
    else {
        return Ok(());
    };
    let bot_id = ctx.cache.current_user().id;
    let addressed = message.mentions_user_id(bot_id)
        || message
            .referenced_message
            .as_ref()
            .is_some_and(|replied| replied.author.id == bot_id);
    let unprompted = match mode {
        ReplyMode::Mention => false,
        ReplyMode::Sometimes => rand::random_bool(ai.config.auto_reply_chance),
        ReplyMode::Always => true,
    };
    let triggered = addressed || unprompted;
    if !triggered || !ai.try_reserve(channel.get()) {
        return Ok(());
    }

    // Stops when dropped.
    let _typing = channel.start_typing(&ctx.http);
    let lang = i18n::guild_lang(&data.pool, &ctx.cache, guild_id).await;
    let Err(err) = answer(ctx, ai, &data.pool, message, bot_id, lang).await else {
        return Ok(());
    };
    tracing::warn!(%guild_id, %channel, "AI answer failed: {err:#}");
    guild_log::send_to(
        ctx.http.clone(),
        data.pool.clone(),
        guild_id,
        t!(
            lang,
            "ai.log_failed",
            channel = channel.mention(),
            error = format!("{err:#}")
        ),
    );
    // Silence is fine for an unprompted reply, not when someone asked.
    if addressed {
        message.reply(ctx, t!(lang, "ai.try_later")).await?;
    }
    Ok(())
}

async fn answer(
    ctx: &serenity::Context,
    ai: &Ai,
    pool: &SqlitePool,
    message: &Message,
    bot_id: serenity::UserId,
    lang: Lang,
) -> Result<()> {
    let history = history(ctx, message.channel_id, Some(message.id), ai).await?;
    let input = readable(ctx, message, &strip_mention(&message.content, bot_id.get()));
    let provider = ai.active_provider(pool).await?;
    let (generated, model) = ai
        .generate(
            &provider,
            &prompt::build(lang, &history, &author_name(message), &input),
        )
        .await?;
    tracing::info!(
        guild_id = ?message.guild_id,
        channel = %message.channel_id,
        provider,
        model,
        finish_reason = generated.finish_reason,
        "AI answered a message"
    );
    // Also when the model returns no text (e.g. blocked by its safety filters).
    let empty = t!(lang, "ai.empty_answer");
    let text = match generated.text.trim() {
        "" => empty.as_str(),
        text => text,
    };
    for (index, part) in prompt::split(text, MAX_MESSAGE_CHARS)
        .into_iter()
        .enumerate()
    {
        // The model may write @everyone or mentions (also on a prompt's request): never ping.
        let mut reply = CreateMessage::new()
            .content(part)
            .allowed_mentions(CreateAllowedMentions::new());
        if index == 0 {
            reply = reply.reference_message(message);
        }
        message.channel_id.send_message(&ctx.http, reply).await?;
    }
    Ok(())
}

/// `text` without mentions of the bot (`<@id>`, legacy `<@!id>`), which the model does not need.
fn strip_mention(text: &str, bot_id: u64) -> String {
    text.replace(&format!("<@{bot_id}>"), "")
        .replace(&format!("<@!{bot_id}>"), "")
}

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
    /// AI answers here, unprompted according to `mode`.
    Allowed { mode: ReplyMode },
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

fn channel_access(channels: &[(i64, ReplyMode)], channel_id: i64) -> Access {
    if channels.is_empty() {
        return Access::Allowed {
            mode: ReplyMode::Mention,
        };
    }
    match channels.iter().find(|(id, _)| *id == channel_id) {
        Some(&(_, mode)) => Access::Allowed { mode },
        None => Access::OtherChannel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_mention_is_stripped() {
        assert_eq!(strip_mention("<@42> ahoj <@!42>", 42).trim(), "ahoj");
        assert_eq!(strip_mention("<@43> ahoj", 42), "<@43> ahoj");
    }

    #[test]
    fn channel_list_decides_access() {
        let allowed = |mode| Access::Allowed { mode };
        assert_eq!(channel_access(&[], 1), allowed(ReplyMode::Mention));
        let channels = [
            (1, ReplyMode::Sometimes),
            (2, ReplyMode::Mention),
            (4, ReplyMode::Always),
        ];
        assert_eq!(channel_access(&channels, 1), allowed(ReplyMode::Sometimes));
        assert_eq!(channel_access(&channels, 2), allowed(ReplyMode::Mention));
        assert_eq!(channel_access(&channels, 4), allowed(ReplyMode::Always));
        assert_eq!(channel_access(&channels, 3), Access::OtherChannel);
    }
}
