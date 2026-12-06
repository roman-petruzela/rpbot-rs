//! Music: `/play`, `/queue`, `/nowplaying`, `/pause`, `/resume`, `/skip`, `/stop`.
//! Playback and the queue are handled in `music`.

use std::time::Duration;

use anyhow::Context as _;
use poise::CreateReply;
use poise::serenity_prelude::{self as serenity, ChannelId, Mentionable, UserId};
use songbird::tracks::PlayMode;

use crate::bot::{Context, Error};
use crate::db;
use crate::i18n::{self, Lang, t};

use super::{guild_key, reply};

/// How many queued tracks `/queue` lists.
const QUEUE_LINES: usize = 10;

/// Pustí skladbu (odkaz nebo hledání na YouTube), nebo ji přidá do fronty.
#[poise::command(slash_command, guild_only)]
pub async fn play(
    ctx: Context<'_>,
    #[rename = "skladba"]
    #[description = "Odkaz (YouTube, SoundCloud, …) nebo co hledat na YouTube"]
    #[max_length = 500]
    query: String,
) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let lang = i18n::lang(ctx).await;
    let music = &ctx.data().music;
    let Some(voice) = user_channel(ctx) else {
        return reply(ctx, &t!(lang, "music.not_in_voice")).await;
    };
    if let Some(bot_channel) = music.bot_channel(guild_id)
        && bot_channel != voice
        && music.current(guild_id).is_some()
    {
        let text = t!(
            lang,
            "music.playing_elsewhere",
            channel = bot_channel.mention()
        );
        return reply(ctx, &text).await;
    }
    if let Some(problem) = voice_permission_problem(ctx, lang, voice) {
        return reply(ctx, &problem).await;
    }
    let pool = &ctx.data().pool;
    let key = guild_key(ctx)?;
    let max = music.config().max_queue;
    if db::music::len(pool, key).await? >= i64::from(max) {
        return reply(ctx, &t!(lang, "music.queue_full", max = max)).await;
    }

    // yt-dlp takes longer than Discord's 3 s reply deadline.
    ctx.defer().await?;
    let found = match music.find(&query, lang).await {
        Ok(found) => found,
        Err(err) => {
            tracing::warn!(%guild_id, query, "cannot find track: {err:#}");
            return say(ctx, &t!(lang, "music.not_found")).await;
        }
    };
    db::music::push(
        pool,
        key,
        &found.url,
        &found.title,
        ctx.author().id.get() as i64,
    )
    .await?;
    // The first track of the queue is the one playing (or about to play).
    let ahead = db::music::len(pool, key).await? - 1;
    let text = if ahead == 0 {
        t!(lang, "music.added", title = found.title)
    } else {
        t!(lang, "music.queued", position = ahead, title = found.title)
    };
    say(ctx, &text).await?;
    if let Err(err) = music.start(guild_id, voice, ctx.channel_id()).await {
        tracing::warn!(%guild_id, channel = %voice, "cannot start music: {err:#}");
        return say(ctx, &t!(lang, "music.cannot_start")).await;
    }
    Ok(())
}

/// Ukáže frontu skladeb.
#[poise::command(slash_command, guild_only)]
pub async fn queue(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let lang = i18n::lang(ctx).await;
    let tracks = db::music::list(&ctx.data().pool, guild_key(ctx)?).await?;
    let Some((first, rest)) = tracks.split_first() else {
        return say(ctx, &t!(lang, "music.queue_empty")).await;
    };
    let mut lines = Vec::new();
    if ctx.data().music.current(guild_id).is_some() {
        lines.push(t!(lang, "music.queue_playing", title = first.title));
    } else {
        lines.push(t!(lang, "music.queue_next", title = first.title));
    }
    if !rest.is_empty() {
        lines.push(t!(lang, "music.queue_following"));
        for (index, track) in rest.iter().take(QUEUE_LINES).enumerate() {
            lines.push(format!("{}. {}", index + 1, track.title));
        }
        if rest.len() > QUEUE_LINES {
            lines.push(t!(
                lang,
                "music.queue_more",
                count = rest.len() - QUEUE_LINES
            ));
        }
    }
    say(ctx, &lines.join("\n")).await
}

/// Ukáže, co právě hraje.
#[poise::command(slash_command, guild_only)]
pub async fn nowplaying(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let lang = i18n::lang(ctx).await;
    let music = &ctx.data().music;
    let pool = &ctx.data().pool;
    let key = guild_key(ctx)?;
    let (Some((_, handle)), Some(track)) =
        (music.current(guild_id), db::music::head(pool, key).await?)
    else {
        return say(ctx, &t!(lang, "music.nothing_playing")).await;
    };
    let state = handle.get_info().await.ok();
    let paused = state
        .as_ref()
        .is_some_and(|state| state.playing == PlayMode::Pause);
    let mut lines = vec![
        if paused {
            t!(
                lang,
                "music.now_paused",
                title = track.title,
                source = track.source
            )
        } else {
            t!(
                lang,
                "music.now_playing",
                title = track.title,
                source = track.source
            )
        },
        t!(
            lang,
            "music.now_added_by",
            user = UserId::new(track.requested_by as u64).mention()
        ),
    ];
    if let Some(state) = state {
        lines.push(t!(lang, "music.now_time", time = minutes(state.position)));
    }
    lines.push(t!(
        lang,
        "music.now_remaining",
        count = db::music::len(pool, key).await? - 1
    ));
    if let Some(channel) = music.bot_channel(guild_id) {
        lines.push(t!(lang, "music.now_channel", channel = channel.mention()));
    }
    say(ctx, &lines.join("\n")).await
}

/// Pozastaví přehrávání.
#[poise::command(slash_command, guild_only)]
pub async fn pause(ctx: Context<'_>) -> Result<(), Error> {
    let Some(handle) = controlled_track(ctx).await? else {
        return Ok(());
    };
    let lang = i18n::lang(ctx).await;
    if handle.get_info().await?.playing == PlayMode::Pause {
        return reply(ctx, &t!(lang, "music.already_paused")).await;
    }
    handle.pause()?;
    say(ctx, &t!(lang, "music.paused")).await
}

/// Pokračuje v pozastaveném přehrávání.
#[poise::command(slash_command, guild_only)]
pub async fn resume(ctx: Context<'_>) -> Result<(), Error> {
    let Some(handle) = controlled_track(ctx).await? else {
        return Ok(());
    };
    let lang = i18n::lang(ctx).await;
    if handle.get_info().await?.playing != PlayMode::Pause {
        return reply(ctx, &t!(lang, "music.not_paused")).await;
    }
    handle.play()?;
    say(ctx, &t!(lang, "music.resumed")).await
}

/// Přeskočí aktuální skladbu.
#[poise::command(slash_command, guild_only)]
pub async fn skip(ctx: Context<'_>) -> Result<(), Error> {
    if controlled_track(ctx).await?.is_none() {
        return Ok(());
    }
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let title = db::music::head(&ctx.data().pool, guild_key(ctx)?)
        .await?
        .map(|track| track.title)
        .unwrap_or_default();
    let lang = i18n::lang(ctx).await;
    if !ctx.data().music.skip(guild_id).await? {
        return reply(ctx, &t!(lang, "music.nothing_playing")).await;
    }
    say(ctx, &t!(lang, "music.skipped", title = title)).await
}

/// Zastaví přehrávání, smaže frontu a odpojí bota.
#[poise::command(slash_command, guild_only)]
pub async fn stop(ctx: Context<'_>) -> Result<(), Error> {
    if let Some(problem) = listener_problem(ctx, i18n::lang(ctx).await) {
        return reply(ctx, &problem).await;
    }
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    ctx.data().music.stop(guild_id).await?;
    say(ctx, &t!(i18n::lang(ctx).await, "music.stopped")).await
}

/// Public reply that pings nobody (track titles come from the internet).
async fn say(ctx: Context<'_>, content: &str) -> Result<(), Error> {
    ctx.send(
        CreateReply::default()
            .content(content)
            .allowed_mentions(serenity::CreateAllowedMentions::new()),
    )
    .await?;
    Ok(())
}

/// Voice channel of the command's author.
fn user_channel(ctx: Context<'_>) -> Option<ChannelId> {
    ctx.guild()?.voice_states.get(&ctx.author().id)?.channel_id
}

/// Why the bot cannot play in `channel`; `None` when it can (or the cache does not know).
pub(super) fn voice_permission_problem(
    ctx: Context<'_>,
    lang: Lang,
    channel: ChannelId,
) -> Option<String> {
    let bot = ctx.cache().current_user().id;
    let guild = ctx.guild()?;
    let permissions =
        guild.user_permissions_in(guild.channels.get(&channel)?, guild.members.get(&bot)?);
    if !permissions.connect() {
        Some(t!(lang, "music.no_connect"))
    } else if !permissions.speak() {
        Some(t!(lang, "music.no_speak"))
    } else {
        None
    }
}

/// Why the author may not control the music: only listeners in the bot's channel may.
fn listener_problem(ctx: Context<'_>, lang: Lang) -> Option<String> {
    let guild_id = ctx.guild_id()?;
    let Some(bot_channel) = ctx.data().music.bot_channel(guild_id) else {
        return Some(t!(lang, "music.bot_not_connected"));
    };
    (user_channel(ctx) != Some(bot_channel)).then(|| {
        t!(
            lang,
            "music.listeners_only",
            channel = bot_channel.mention()
        )
    })
}

/// The current track, when the author may control it; otherwise replies why not.
async fn controlled_track(
    ctx: Context<'_>,
) -> Result<Option<songbird::tracks::TrackHandle>, Error> {
    let lang = i18n::lang(ctx).await;
    if let Some(problem) = listener_problem(ctx, lang) {
        reply(ctx, &problem).await?;
        return Ok(None);
    }
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    match ctx.data().music.current(guild_id) {
        Some((_, handle)) => Ok(Some(handle)),
        None => {
            reply(ctx, &t!(lang, "music.nothing_playing")).await?;
            Ok(None)
        }
    }
}

/// `m:ss`, or `h:mm:ss` from one hour.
fn minutes(duration: Duration) -> String {
    let secs = duration.as_secs();
    let (hours, minutes, secs) = (secs / 3600, secs / 60 % 60, secs % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_format() {
        assert_eq!(minutes(Duration::from_secs(5)), "0:05");
        assert_eq!(minutes(Duration::from_secs(754)), "12:34");
        assert_eq!(minutes(Duration::from_secs(3723)), "1:02:03");
    }
}
