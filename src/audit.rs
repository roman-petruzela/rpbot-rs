//! Audit log: gateway events (members, messages, voice, roles) written to the guild's log
//! channels by kind (`guild_log::event`). Commands and errors are logged where they are handled.
//!
//! Discord does not send the text of a deleted or edited message, so the bot remembers the
//! last few hundred messages in memory ([`MessageCache`]). Nothing is stored in the database.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use poise::serenity_prelude::{self as serenity, Mentionable};
use serenity::{
    ChannelId, GuildId, Member, MessageId, MessageUpdateEvent, Permissions, Role, RoleId, User,
    UserId, VoiceState,
};

use crate::bot::{Data, permission_names};
use crate::db::log_channels::LogKind;
use crate::guild_log;
use crate::i18n::{Lang, t};

/// Messages remembered across all guilds; the oldest is forgotten first.
const CACHE_CAPACITY: usize = 300;
/// Text kept per message, so the cache stays small (about 1 MB at most).
const CACHED_CHARS: usize = 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct CachedMessage {
    author: UserId,
    bot: bool,
    content: String,
}

impl CachedMessage {
    fn new(author: &User, content: &str) -> Self {
        Self {
            author: author.id,
            bot: author.bot,
            content: content.chars().take(CACHED_CHARS).collect(),
        }
    }
}

#[derive(Default)]
struct Inner {
    messages: HashMap<MessageId, CachedMessage>,
    /// Insertion order; may contain ids already removed from `messages`.
    order: VecDeque<MessageId>,
}

/// The most recent guild messages, kept to log the text of deleted and edited ones.
#[derive(Default)]
pub struct MessageCache(Mutex<Inner>);

impl MessageCache {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // The data stays consistent even if a holder panicked.
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn insert(&self, id: MessageId, message: CachedMessage) {
        let mut inner = self.lock();
        if inner.messages.insert(id, message).is_none() {
            inner.order.push_back(id);
            if inner.order.len() > CACHE_CAPACITY
                && let Some(oldest) = inner.order.pop_front()
            {
                inner.messages.remove(&oldest);
            }
        }
    }

    fn remove(&self, id: MessageId) -> Option<CachedMessage> {
        self.lock().messages.remove(&id)
    }

    /// Stores the edited text; returns the message as it was before, if it was remembered.
    fn edit(&self, id: MessageId, content: &str) -> Option<CachedMessage> {
        let mut inner = self.lock();
        let message = inner.messages.get_mut(&id)?;
        let old = message.clone();
        message.content = content.chars().take(CACHED_CHARS).collect();
        Some(old)
    }
}

/// Remembers a new guild message.
pub fn message_created(data: &Data, message: &serenity::Message) {
    if message.guild_id.is_some() {
        data.messages.insert(
            message.id,
            CachedMessage::new(&message.author, &message.content),
        );
    }
}

pub async fn message_deleted(
    ctx: &serenity::Context,
    data: &Data,
    channel: ChannelId,
    id: MessageId,
    guild_id: Option<GuildId>,
) {
    let Some(guild_id) = guild_id else {
        return;
    };
    let cached = data.messages.remove(id);
    // The bot's own messages (announcements, replies) are not worth a line.
    if cached.as_ref().is_some_and(|message| message.bot) {
        return;
    }
    guild_log::event(ctx, &data.pool, guild_id, LogKind::Messages, |lang| {
        Some(match cached {
            Some(message) => t!(
                lang,
                "audit.message_deleted",
                user = message.author.mention(),
                channel = channel.mention(),
                content = shown(lang, &message.content)
            ),
            None => t!(
                lang,
                "audit.message_deleted_unknown",
                channel = channel.mention()
            ),
        })
    })
    .await;
}

pub async fn message_edited(ctx: &serenity::Context, data: &Data, event: &MessageUpdateEvent) {
    // Updates without text are embeds being resolved, pins and the like.
    let (Some(guild_id), Some(content)) = (event.guild_id, &event.content) else {
        return;
    };
    let Some(old) = data.messages.edit(event.id, content) else {
        return;
    };
    let new: String = content.chars().take(CACHED_CHARS).collect();
    if old.bot || old.content == new {
        return;
    }
    let link = format!(
        "https://discord.com/channels/{guild_id}/{}/{}",
        event.channel_id, event.id
    );
    guild_log::event(ctx, &data.pool, guild_id, LogKind::Messages, |lang| {
        Some(t!(
            lang,
            "audit.message_edited",
            user = old.author.mention(),
            channel = event.channel_id.mention(),
            link = link,
            old = shown(lang, &old.content),
            new = shown(lang, &new)
        ))
    })
    .await;
}

/// Message text for a log line; messages with only an attachment or sticker have none.
fn shown(lang: Lang, content: &str) -> String {
    if content.is_empty() {
        t!(lang, "audit.no_text")
    } else {
        content.to_owned()
    }
}

pub async fn member_joined(ctx: &serenity::Context, data: &Data, member: &Member) {
    guild_log::event(ctx, &data.pool, member.guild_id, LogKind::Members, |lang| {
        Some(t!(
            lang,
            "audit.member_joined",
            user = member.mention(),
            name = member.user.name
        ))
    })
    .await;
}

pub async fn member_left(ctx: &serenity::Context, data: &Data, guild_id: GuildId, user: &User) {
    guild_log::event(ctx, &data.pool, guild_id, LogKind::Members, |lang| {
        Some(t!(
            lang,
            "audit.member_left",
            user = user.mention(),
            name = user.name
        ))
    })
    .await;
}

pub async fn voice(
    ctx: &serenity::Context,
    data: &Data,
    old: Option<&VoiceState>,
    new: &VoiceState,
) {
    let Some(guild_id) = new.guild_id else {
        return;
    };
    // Bots (music) come and go with their commands.
    if new.member.as_ref().is_some_and(|member| member.user.bot) {
        return;
    }
    let before = old.and_then(|state| state.channel_id);
    guild_log::event(ctx, &data.pool, guild_id, LogKind::Voice, |lang| {
        voice_text(lang, new.user_id, before, new.channel_id)
    })
    .await;
}

/// The log line for a member going from `before` to `after`; `None` when the channel is the same
/// (mute, deafen, stream).
fn voice_text(
    lang: Lang,
    user: UserId,
    before: Option<ChannelId>,
    after: Option<ChannelId>,
) -> Option<String> {
    let user = user.mention();
    match (before, after) {
        (None, Some(to)) => Some(t!(
            lang,
            "audit.voice_joined",
            user = user,
            channel = to.mention()
        )),
        (Some(from), None) => Some(t!(
            lang,
            "audit.voice_left",
            user = user,
            channel = from.mention()
        )),
        (Some(from), Some(to)) if from != to => Some(t!(
            lang,
            "audit.voice_moved",
            user = user,
            from = from.mention(),
            to = to.mention()
        )),
        _ => None,
    }
}

pub async fn role_created(ctx: &serenity::Context, data: &Data, role: &Role) {
    guild_log::event(ctx, &data.pool, role.guild_id, LogKind::Roles, |lang| {
        Some(t!(
            lang,
            "audit.role_created",
            role = role.mention(),
            name = role.name
        ))
    })
    .await;
}

pub async fn role_deleted(
    ctx: &serenity::Context,
    data: &Data,
    guild_id: GuildId,
    id: RoleId,
    old: Option<&Role>,
) {
    guild_log::event(ctx, &data.pool, guild_id, LogKind::Roles, |lang| {
        let name = old.map_or_else(|| id.to_string(), |role| role.name.clone());
        Some(t!(lang, "audit.role_deleted", name = name))
    })
    .await;
}

/// Name, colour and permissions of a role, the changes worth a log line.
type RoleProps<'a> = (&'a str, u32, Permissions);

pub async fn role_updated(ctx: &serenity::Context, data: &Data, old: Option<&Role>, new: &Role) {
    // Without the old role there is nothing to compare, and moving a role in the list changes
    // other roles' positions only, which is not logged.
    let Some(old) = old else {
        return;
    };
    let old_props = (old.name.as_str(), old.colour.0, old.permissions);
    let new_props = (new.name.as_str(), new.colour.0, new.permissions);
    guild_log::event(ctx, &data.pool, new.guild_id, LogKind::Roles, |lang| {
        let changes = role_changes(lang, old_props, new_props);
        (!changes.is_empty()).then(|| {
            t!(
                lang,
                "audit.role_changed",
                role = new.mention(),
                changes = changes.join("; ")
            )
        })
    })
    .await;
}

fn role_changes(lang: Lang, old: RoleProps, new: RoleProps) -> Vec<String> {
    let mut changes = Vec::new();
    if old.0 != new.0 {
        changes.push(t!(lang, "audit.role_name", old = old.0, new = new.0));
    }
    if old.1 != new.1 {
        changes.push(t!(
            lang,
            "audit.role_color",
            old = format!("#{:06x}", old.1),
            new = format!("#{:06x}", new.1)
        ));
    }
    let added = new.2 - old.2;
    if !added.is_empty() {
        changes.push(t!(
            lang,
            "audit.role_perms_added",
            permissions = permission_names(lang, added)
        ));
    }
    let removed = old.2 - new.2;
    if !removed.is_empty() {
        changes.push(t!(
            lang,
            "audit.role_perms_removed",
            permissions = permission_names(lang, removed)
        ));
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(content: &str) -> CachedMessage {
        CachedMessage {
            author: UserId::new(1),
            bot: false,
            content: content.to_owned(),
        }
    }

    #[test]
    fn cache_forgets_the_oldest_message() {
        let cache = MessageCache::default();
        for id in 1..=CACHE_CAPACITY as u64 + 1 {
            cache.insert(MessageId::new(id), message("x"));
        }
        assert_eq!(cache.remove(MessageId::new(1)), None);
        assert!(cache.remove(MessageId::new(2)).is_some());
        assert!(
            cache
                .remove(MessageId::new(CACHE_CAPACITY as u64 + 1))
                .is_some()
        );
    }

    #[test]
    fn edit_returns_the_old_text_and_keeps_the_new_one() {
        let cache = MessageCache::default();
        let id = MessageId::new(5);
        assert_eq!(cache.edit(id, "unknown"), None);
        cache.insert(id, message("before"));
        assert_eq!(cache.edit(id, "after").unwrap().content, "before");
        assert_eq!(cache.remove(id).unwrap().content, "after");
    }

    #[test]
    fn cached_text_is_cut() {
        let long = "ž".repeat(CACHED_CHARS + 50);
        let cache = MessageCache::default();
        let id = MessageId::new(7);
        cache.insert(id, CachedMessage::new(&User::default(), &long));
        assert_eq!(
            cache.remove(id).unwrap().content.chars().count(),
            CACHED_CHARS
        );
    }

    #[test]
    fn voice_lines() {
        let (a, b) = (Some(ChannelId::new(1)), Some(ChannelId::new(2)));
        let user = UserId::new(9);
        assert!(
            voice_text(Lang::En, user, None, a)
                .unwrap()
                .contains("joined")
        );
        assert!(
            voice_text(Lang::En, user, a, None)
                .unwrap()
                .contains("left")
        );
        assert!(voice_text(Lang::En, user, a, b).unwrap().contains("moved"));
        assert_eq!(voice_text(Lang::En, user, a, a), None);
        assert_eq!(voice_text(Lang::En, user, None, None), None);
    }

    #[test]
    fn role_changes_list_only_differences() {
        let old = (
            "Mods",
            0x112233,
            Permissions::KICK_MEMBERS | Permissions::SPEAK,
        );
        assert!(role_changes(Lang::En, old, old).is_empty());
        let new = (
            "Staff",
            0x112233,
            Permissions::KICK_MEMBERS | Permissions::BAN_MEMBERS,
        );
        let changes = role_changes(Lang::En, old, new);
        assert_eq!(changes.len(), 3);
        assert!(changes[0].contains("Mods") && changes[0].contains("Staff"));
        assert!(changes[1].contains("Ban Members"));
        assert!(changes[2].contains("Speak"));
    }
}
