//! Music playback: the queue lives in the database (`db::music`), songbird plays its first track.
//!
//! `/play` appends a track and, when nothing plays, joins the voice channel and calls
//! [`Music::play_next`]. When a track ends (finished or failed), songbird calls [`TrackEnd`],
//! which removes it from the queue and plays the next one. `/skip` and `/stop` take the
//! current track away first, so the end event of a track stopped by them is ignored.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow};
use async_trait::async_trait;
use poise::serenity_prelude::{self as serenity, ChannelId, GuildId, Mentionable, UserId};
use songbird::input::YoutubeDl;
use songbird::tracks::{PlayMode, TrackHandle};
use songbird::{Event, EventContext, EventHandler, Songbird, TrackEvent};
use sqlx::SqlitePool;

use crate::config::MusicConfig;
use crate::db::music::{self as db, Session, Track};

/// How long yt-dlp may take to find a track.
const FIND_TIMEOUT: Duration = Duration::from_secs(60);

/// Music state shared by commands and songbird's event handlers; cheap to clone.
#[derive(Clone)]
pub struct Music(Arc<Inner>);

struct Inner {
    config: MusicConfig,
    /// songbird's lazy inputs need a `'static` program name; leaked once at start-up.
    yt_dlp: &'static str,
    /// For audio streams: no overall timeout, a track may play for hours.
    client: reqwest::Client,
    pool: SqlitePool,
    http: Arc<serenity::Http>,
    cache: Arc<serenity::Cache>,
    songbird: Arc<Songbird>,
    /// Queue id and handle of the track playing (or paused) in each guild.
    current: Mutex<HashMap<GuildId, (i64, TrackHandle)>>,
}

/// A track found by yt-dlp.
pub struct Found {
    /// Page URL (not the stream URL, which expires).
    pub url: String,
    pub title: String,
}

impl Music {
    pub fn new(
        config: &MusicConfig,
        pool: SqlitePool,
        http: Arc<serenity::Http>,
        cache: Arc<serenity::Cache>,
        songbird: Arc<Songbird>,
    ) -> Self {
        Self(Arc::new(Inner {
            config: config.clone(),
            yt_dlp: config.yt_dlp.clone().leak(),
            client: reqwest::Client::new(),
            pool,
            http,
            cache,
            songbird,
            current: Mutex::default(),
        }))
    }

    pub fn config(&self) -> &MusicConfig {
        &self.0.config
    }

    fn current_map(&self) -> MutexGuard<'_, HashMap<GuildId, (i64, TrackHandle)>> {
        self.0
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Queue id and handle of the track playing (or paused) in the guild.
    pub fn current(&self, guild: GuildId) -> Option<(i64, TrackHandle)> {
        self.current_map().get(&guild).cloned()
    }

    /// Voice channel the bot is connected to in the guild.
    pub fn bot_channel(&self, guild: GuildId) -> Option<ChannelId> {
        let bot = self.0.cache.current_user().id;
        self.0
            .cache
            .guild(guild)?
            .voice_states
            .get(&bot)?
            .channel_id
    }

    fn ytdl(&self, query: &str, search: bool) -> YoutubeDl<'static> {
        let client = self.0.client.clone();
        let ytdl = if search {
            YoutubeDl::new_search_ytdl_like(self.0.yt_dlp, client, query.to_owned())
        } else {
            YoutubeDl::new_ytdl_like(self.0.yt_dlp, client, query.to_owned())
        };
        ytdl.user_args(self.0.config.yt_dlp_args.clone())
    }

    /// Looks up a URL, or searches YouTube for anything else.
    pub async fn find(&self, query: &str) -> Result<Found> {
        let search = !(query.starts_with("https://") || query.starts_with("http://"));
        let mut ytdl = self.ytdl(query, search);
        let results = tokio::time::timeout(FIND_TIMEOUT, ytdl.query(1))
            .await
            .map_err(|_| anyhow!("yt-dlp did not finish within {} s", FIND_TIMEOUT.as_secs()))??;
        let found = results.into_iter().next().context("yt-dlp found nothing")?;
        Ok(Found {
            url: found.webpage_url.unwrap_or_else(|| query.to_owned()),
            title: found.title.unwrap_or_else(|| "Neznámý název".to_owned()),
        })
    }

    /// Remembers where the guild listens, joins `voice` and starts the queue if nothing plays.
    pub async fn start(&self, guild: GuildId, voice: ChannelId, text: ChannelId) -> Result<()> {
        let session = Session {
            voice_channel_id: voice.get() as i64,
            text_channel_id: text.get() as i64,
        };
        db::set_session(&self.0.pool, guild.get() as i64, session).await?;
        if self.current(guild).is_some() {
            return Ok(());
        }
        let connected =
            self.0.songbird.get(guild).is_some() && self.bot_channel(guild) == Some(voice);
        if !connected && let Err(err) = self.0.songbird.join(guild, voice).await {
            // songbird keeps the half-created call; drop it.
            self.leave(guild).await;
            return Err(anyhow!(err).context("cannot join the voice channel"));
        }
        self.play_next(guild).await
    }

    /// Plays the first track of the queue; does nothing without a voice connection.
    pub async fn play_next(&self, guild: GuildId) -> Result<()> {
        let Some(call) = self.0.songbird.get(guild) else {
            return Ok(());
        };
        let Some(track) = db::head(&self.0.pool, guild.get() as i64).await? else {
            self.current_map().remove(&guild);
            return Ok(());
        };
        // The stream URL is looked up now: yt-dlp runs again when the track starts.
        let input = self.ytdl(&track.source, false);
        let handle = call.lock().await.play_only_input(input.into());
        self.current_map().insert(guild, (track.id, handle.clone()));
        let end = TrackEnd {
            music: self.clone(),
            guild,
            track: track.clone(),
        };
        handle
            .add_event(Event::Track(TrackEvent::End), end)
            .context("cannot watch the track")?;
        tracing::info!(%guild, title = track.title, "playing");
        self.announce(
            guild,
            format!(
                "Právě hraje: **{}** (přidal {})",
                track.title,
                UserId::new(track.requested_by as u64).mention()
            ),
        )
        .await;
        Ok(())
    }

    /// Takes the current track away, so its end event is ignored; `None` when nothing plays.
    fn take_current(&self, guild: GuildId, id: Option<i64>) -> Option<(i64, TrackHandle)> {
        let mut current = self.current_map();
        if id.is_some_and(|id| {
            current
                .get(&guild)
                .is_none_or(|(current, _)| *current != id)
        }) {
            return None;
        }
        current.remove(&guild)
    }

    /// A track ended by itself (finished or failed): remove it and play the next one.
    async fn track_ended(&self, guild: GuildId, track: Track, error: Option<String>) {
        if self.take_current(guild, Some(track.id)).is_none() {
            // Skipped or stopped: whoever did it takes care of the queue.
            return;
        }
        if let Some(error) = error {
            tracing::warn!(%guild, title = track.title, "track failed: {error}");
            self.announce(
                guild,
                format!("Skladbu **{}** se nepodařilo přehrát.", track.title),
            )
            .await;
        }
        if let Err(err) = self.advance(guild, track.id).await {
            tracing::error!(%guild, "cannot play the next track: {err:#}");
        }
    }

    async fn advance(&self, guild: GuildId, finished: i64) -> Result<()> {
        db::remove(&self.0.pool, finished).await?;
        self.play_next(guild).await
    }

    /// Skips the current track; `false` when nothing plays.
    pub async fn skip(&self, guild: GuildId) -> Result<bool> {
        let Some((id, handle)) = self.take_current(guild, None) else {
            return Ok(false);
        };
        // Fails only when the track has just ended by itself; the queue moves on either way.
        let _ = handle.stop();
        self.advance(guild, id).await?;
        Ok(true)
    }

    /// Clears the queue and leaves the voice channel.
    pub async fn stop(&self, guild: GuildId) -> Result<()> {
        self.take_current(guild, None);
        let key = guild.get() as i64;
        db::clear(&self.0.pool, key).await?;
        db::remove_session(&self.0.pool, key).await?;
        self.leave(guild).await;
        Ok(())
    }

    async fn leave(&self, guild: GuildId) {
        // Fails only when the bot is not connected.
        if let Err(err) = self.0.songbird.remove(guild).await {
            tracing::debug!(%guild, "leave voice: {err}");
        }
    }

    /// Sends `text` to the channel where music was last asked for; failures are only logged.
    async fn announce(&self, guild: GuildId, text: String) {
        let session = match db::session(&self.0.pool, guild.get() as i64).await {
            Ok(Some(session)) => session,
            Ok(None) => return,
            Err(err) => {
                tracing::warn!(%guild, "cannot read music session: {err}");
                return;
            }
        };
        let message = serenity::CreateMessage::new()
            .content(text)
            .allowed_mentions(serenity::CreateAllowedMentions::new());
        let channel = ChannelId::new(session.text_channel_id as u64);
        if let Err(err) = channel.send_message(&self.0.http, message).await {
            tracing::warn!(%guild, %channel, "cannot send music message: {err}");
        }
    }
}

/// Called by songbird when a track stops for any reason (failures included).
struct TrackEnd {
    music: Music,
    guild: GuildId,
    track: Track,
}

#[async_trait]
impl EventHandler for TrackEnd {
    async fn act(&self, ctx: &EventContext<'_>) -> Option<Event> {
        let error = match ctx {
            EventContext::Track([(state, _), ..]) => match &state.playing {
                PlayMode::Errored(err) => Some(err.to_string()),
                _ => None,
            },
            _ => None,
        };
        // Not inline: songbird runs all event handlers one by one in its event task.
        let (music, guild, track) = (self.music.clone(), self.guild, self.track.clone());
        tokio::spawn(async move { music.track_ended(guild, track, error).await });
        None
    }
}
