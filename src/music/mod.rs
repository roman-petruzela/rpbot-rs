//! Music playback: the queue lives in the database (`db::music`), songbird plays its first track.
//!
//! `/play` appends a track and, when nothing plays, joins the voice channel and calls
//! [`Music::play_next`]. When a track ends (finished or failed), songbird calls [`TrackEnd`],
//! which removes it from the queue and plays the next one. `/skip` and `/stop` take the
//! current track away first, so the end event of a track stopped by them is ignored.
//!
//! The bot leaves the voice channel after `idle_disconnect_secs` with an empty queue and after
//! `alone_disconnect_secs` without people. The queue and the session stay in the database when
//! the bot shuts down, so after a restart it rejoins and plays the interrupted track again.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow};
use async_trait::async_trait;
use poise::serenity_prelude::{
    self as serenity, ChannelId, GuildId, Mentionable, UserId, VoiceState,
};
use songbird::input::core::io::MediaSource;
use songbird::input::{
    AudioStream, AudioStreamError, AuxMetadata, Compose, File, Input, YoutubeDl,
};
use songbird::tracks::{PlayMode, TrackHandle};
use songbird::{Event, EventContext, EventHandler, Songbird, TrackEvent};
use sqlx::SqlitePool;
use tokio::task::AbortHandle;

use crate::config::MusicConfig;
use crate::db::music::{self as db, Session, Track};
use crate::i18n::{self, Lang, t};

/// Longest sound `/jumpscare` waits for before leaving.
const JUMPSCARE_MAX: Duration = Duration::from_secs(30);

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
    /// Pending disconnects.
    timers: Mutex<HashMap<(GuildId, Timer), AbortHandle>>,
}

/// Why the bot would leave the voice channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Timer {
    /// The queue is empty.
    Idle,
    /// Nobody listens.
    Alone,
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
            timers: Mutex::default(),
        }))
    }

    pub fn songbird(&self) -> &Songbird {
        &self.0.songbird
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

    fn timer_map(&self) -> MutexGuard<'_, HashMap<(GuildId, Timer), AbortHandle>> {
        self.0.timers.lock().unwrap_or_else(PoisonError::into_inner)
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
    pub async fn find(&self, query: &str, lang: Lang) -> Result<Found> {
        let search = !(query.starts_with("https://") || query.starts_with("http://"));
        let mut ytdl = self.ytdl(query, search);
        let results = tokio::time::timeout(FIND_TIMEOUT, ytdl.query(1))
            .await
            .map_err(|_| anyhow!("yt-dlp did not finish within {} s", FIND_TIMEOUT.as_secs()))??;
        let found = results.into_iter().next().context("yt-dlp found nothing")?;
        Ok(Found {
            url: found.webpage_url.unwrap_or_else(|| query.to_owned()),
            title: found
                .title
                .unwrap_or_else(|| t!(lang, "music.unknown_title")),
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
            self.set_timer(guild, Timer::Idle);
            return Ok(());
        };
        self.cancel_timer(guild, Timer::Idle);
        // The stream URL is looked up now: yt-dlp runs again when the track starts.
        let input = Input::Lazy(Box::new(RetryYtdl(self.ytdl(&track.source, false))));
        let handle = call.lock().await.play_only_input(input);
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
        let lang = self.lang(guild).await;
        self.announce(
            guild,
            t!(
                lang,
                "music.announce_playing",
                title = track.title,
                user = UserId::new(track.requested_by as u64).mention()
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
        if self.0.songbird.get(guild).is_none() {
            // The bot left (shutdown, kicked): the track stays queued for the next start.
            return;
        }
        if self.take_current(guild, Some(track.id)).is_none() {
            // Skipped or stopped: whoever did it takes care of the queue.
            return;
        }
        if let Some(error) = error {
            tracing::warn!(%guild, title = track.title, "track failed: {error}");
            let lang = self.lang(guild).await;
            self.announce(
                guild,
                t!(lang, "music.announce_failed", title = track.title),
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
        self.cancel_timer(guild, Timer::Idle);
        self.cancel_timer(guild, Timer::Alone);
        let key = guild.get() as i64;
        db::clear(&self.0.pool, key).await?;
        db::remove_session(&self.0.pool, key).await?;
        self.leave(guild).await;
        Ok(())
    }

    /// Starts a disconnect timer; an Alone timer that already runs keeps its deadline.
    fn set_timer(&self, guild: GuildId, timer: Timer) {
        let mut timers = self.timer_map();
        let running = timers.get(&(guild, timer));
        if timer == Timer::Alone && running.is_some_and(|task| !task.is_finished()) {
            return;
        }
        let secs = match timer {
            Timer::Idle => self.0.config.idle_disconnect_secs,
            Timer::Alone => self.0.config.alone_disconnect_secs,
        };
        let music = self.clone();
        let task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(secs)).await;
            // In its own task: disconnecting cancels the timers, and with them this task.
            tokio::spawn(async move { music.timer_fired(guild, timer).await });
        });
        if let Some(old) = timers.insert((guild, timer), task.abort_handle()) {
            old.abort();
        }
    }

    fn cancel_timer(&self, guild: GuildId, timer: Timer) {
        if let Some(task) = self.timer_map().remove(&(guild, timer)) {
            task.abort();
        }
    }

    async fn timer_fired(&self, guild: GuildId, timer: Timer) {
        // Checked again: the situation may have changed right before the timer was cancelled.
        let lang = self.lang(guild).await;
        let text = match timer {
            Timer::Idle if self.current(guild).is_none() => t!(
                lang,
                "music.left_idle",
                minutes = self.0.config.idle_disconnect_secs / 60
            ),
            Timer::Alone if self.listeners(guild) == Some(0) => t!(lang, "music.left_alone"),
            _ => return,
        };
        tracing::info!(%guild, ?timer, "leaving voice");
        self.announce(guild, text).await;
        // The queue stays (the next /play continues with it), the session goes.
        self.take_current(guild, None);
        self.cancel_timer(guild, Timer::Idle);
        self.cancel_timer(guild, Timer::Alone);
        if let Err(err) = db::remove_session(&self.0.pool, guild.get() as i64).await {
            tracing::warn!(%guild, "cannot remove music session: {err}");
        }
        self.leave(guild).await;
    }

    /// People (not bots) in the bot's voice channel; `None` when the bot is not connected.
    fn listeners(&self, guild: GuildId) -> Option<usize> {
        let channel = self.bot_channel(guild)?;
        let bot = self.0.cache.current_user().id;
        let guild = self.0.cache.guild(guild)?;
        Some(listeners(guild.voice_states.values(), channel, |user| {
            user == bot || guild.members.get(&user).is_some_and(|m| m.user.bot)
        }))
    }

    /// Any voice state change: follows the bot being moved or disconnected and starts or
    /// cancels the Alone timer.
    pub async fn voice_state_update(&self, state: &VoiceState) {
        let Some(guild) = state.guild_id else {
            return;
        };
        if state.user_id == self.0.cache.current_user().id {
            let Some(channel) = state.channel_id else {
                // Disconnected by someone else (or by the bot itself): drop the call, keep the
                // queue and session, so the next start resumes them.
                self.take_current(guild, None);
                self.cancel_timer(guild, Timer::Idle);
                self.cancel_timer(guild, Timer::Alone);
                self.leave(guild).await;
                return;
            };
            if let Err(err) = self.moved(guild, channel).await {
                tracing::warn!(%guild, "cannot update music session: {err}");
            }
        }
        match self.listeners(guild) {
            Some(0) => self.set_timer(guild, Timer::Alone),
            Some(_) => self.cancel_timer(guild, Timer::Alone),
            None => {}
        }
    }

    /// Remembers the bot's new channel after an admin moved it.
    async fn moved(&self, guild: GuildId, channel: ChannelId) -> Result<()> {
        let key = guild.get() as i64;
        if let Some(mut session) = db::session(&self.0.pool, key).await?
            && session.voice_channel_id != channel.get() as i64
        {
            session.voice_channel_id = channel.get() as i64;
            db::set_session(&self.0.pool, key, session).await?;
        }
        Ok(())
    }

    /// The guild became available (start-up, reconnect): rejoins a session interrupted by a
    /// restart when people are still in its channel, otherwise forgets the session.
    pub async fn guild_available(&self, guild: &serenity::Guild) -> Result<()> {
        if self.0.songbird.get(guild.id).is_some() {
            return Ok(());
        }
        let key = guild.id.get() as i64;
        let Some(session) = db::session(&self.0.pool, key).await? else {
            return Ok(());
        };
        let voice = ChannelId::new(session.voice_channel_id as u64);
        let bot = self.0.cache.current_user().id;
        let people = listeners(guild.voice_states.values(), voice, |user| {
            user == bot || guild.members.get(&user).is_some_and(|m| m.user.bot)
        });
        if people == 0 || db::len(&self.0.pool, key).await? == 0 {
            db::remove_session(&self.0.pool, key).await?;
            return Ok(());
        }
        tracing::info!(guild = %guild.id, channel = %voice, "resuming music");
        let lang = self.lang(guild.id).await;
        self.announce(guild.id, t!(lang, "music.resuming")).await;
        let text = ChannelId::new(session.text_channel_id as u64);
        self.start(guild.id, voice, text).await
    }

    /// Joins `channel`, plays `sound` once and leaves. The caller checks the bot is not in a
    /// voice channel of the guild yet (music would be cut off).
    pub async fn jumpscare(
        &self,
        guild: GuildId,
        channel: ChannelId,
        sound: PathBuf,
    ) -> Result<()> {
        let call = match self.0.songbird.join(guild, channel).await {
            Ok(call) => call,
            Err(err) => {
                self.leave(guild).await;
                return Err(anyhow!(err).context("cannot join the voice channel"));
            }
        };
        let handle = call.lock().await.play_only_input(File::new(sound).into());
        // shortcut: polls the track state instead of an end event; fine for a few seconds of sound.
        let _ = tokio::time::timeout(JUMPSCARE_MAX, async {
            while handle
                .get_info()
                .await
                .is_ok_and(|state| !state.playing.is_done())
            {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        })
        .await;
        self.leave(guild).await;
        Ok(())
    }

    async fn leave(&self, guild: GuildId) {
        // Fails only when the bot is not connected.
        if let Err(err) = self.0.songbird.remove(guild).await {
            tracing::debug!(%guild, "leave voice: {err}");
        }
    }

    async fn lang(&self, guild: GuildId) -> Lang {
        i18n::guild_lang(&self.0.pool, &self.0.cache, guild).await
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

/// Leaves every voice channel before a shutdown; queues and sessions stay for the next start.
pub async fn leave_all(songbird: &Songbird) {
    let guilds: Vec<_> = songbird.iter().map(|(guild, _)| guild).collect();
    for guild in guilds {
        if let Err(err) = songbird.remove(guild).await {
            tracing::warn!(?guild, "cannot leave voice: {err}");
        }
    }
}

/// How many voice states in `channel` are not bots.
fn listeners<'a>(
    states: impl Iterator<Item = &'a VoiceState>,
    channel: ChannelId,
    is_bot: impl Fn(UserId) -> bool,
) -> usize {
    states
        .filter(|state| state.channel_id == Some(channel) && !is_bot(state.user_id))
        .count()
}

/// Called by songbird when a track stops for any reason (failures included).
struct TrackEnd {
    music: Music,
    guild: GuildId,
    track: Track,
}

/// `YoutubeDl` that retries a stream URL answered with 403: YouTube rejects a fresh URL for
/// the first seconds after yt-dlp has made it.
struct RetryYtdl(YoutubeDl<'static>);

/// Fresh URLs worked after 2-4 s in practice.
const STREAM_ATTEMPTS: u32 = 6;
const STREAM_RETRY_DELAY: Duration = Duration::from_secs(1);

#[async_trait]
impl Compose for RetryYtdl {
    fn create(&mut self) -> Result<AudioStream<Box<dyn MediaSource>>, AudioStreamError> {
        Err(AudioStreamError::Unsupported)
    }

    async fn create_async(
        &mut self,
    ) -> Result<AudioStream<Box<dyn MediaSource>>, AudioStreamError> {
        let result = self.0.query(1).await?.swap_remove(0);
        let mut attempt = 1;
        loop {
            match self.0.get_stream(&result).await {
                Err(AudioStreamError::Fail(err))
                    if attempt < STREAM_ATTEMPTS && err.to_string().contains("403") =>
                {
                    tracing::debug!(attempt, "stream URL not ready yet (403), retrying");
                    tokio::time::sleep(STREAM_RETRY_DELAY).await;
                    attempt += 1;
                }
                other => return other,
            }
        }
    }

    fn should_create_async(&self) -> bool {
        true
    }

    async fn aux_metadata(&mut self) -> Result<AuxMetadata, AudioStreamError> {
        self.0.aux_metadata().await
    }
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

#[cfg(test)]
mod tests {

    use super::*;

    fn state(user: u64, channel: Option<u64>) -> VoiceState {
        serde_json::from_value(serde_json::json!({
            "channel_id": channel.map(|id| id.to_string()),
            "user_id": user.to_string(),
            "session_id": "s",
            "deaf": false, "mute": false, "self_deaf": false, "self_mute": false, "self_video": false,
            "suppress": false, "request_to_speak_timestamp": null
        }))
        .unwrap()
    }

    #[test]
    fn bots_are_not_listeners() {
        let states = [
            state(1, Some(10)),
            state(2, Some(10)),
            state(3, Some(20)),
            state(4, None),
        ];
        let is_bot = |user: UserId| user.get() == 1;
        assert_eq!(listeners(states.iter(), ChannelId::new(10), is_bot), 1);
        assert_eq!(listeners(states.iter(), ChannelId::new(20), is_bot), 1);
        assert_eq!(listeners(states.iter(), ChannelId::new(30), is_bot), 0);
    }
}
