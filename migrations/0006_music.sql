-- Music: the queue of every guild and where the bot plays, so both survive a restart.
CREATE TABLE music_queue (
    -- Insertion order; the lowest id of a guild is the track playing now.
    id           INTEGER PRIMARY KEY NOT NULL,
    guild_id     INTEGER NOT NULL,
    -- Page URL of the track; the stream URL expires, so it is resolved right before playing.
    source       TEXT NOT NULL,
    title        TEXT NOT NULL,
    requested_by INTEGER NOT NULL
) STRICT;

CREATE INDEX music_queue_guild ON music_queue (guild_id, id);

-- Guilds where the bot is connected for music.
CREATE TABLE music_sessions (
    guild_id         INTEGER PRIMARY KEY NOT NULL,
    voice_channel_id INTEGER NOT NULL,
    -- Where "now playing" and disconnect messages go.
    text_channel_id  INTEGER NOT NULL
) STRICT;
