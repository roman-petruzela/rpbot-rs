-- Temporary voice rooms created by the bot, so empty ones can still be deleted after a restart.
CREATE TABLE temp_voice_channels (
    channel_id INTEGER PRIMARY KEY NOT NULL,
    guild_id   INTEGER NOT NULL,
    -- Member the room was created for; may lock it and deny others.
    owner_id   INTEGER NOT NULL
) STRICT;

CREATE INDEX temp_voice_channels_guild ON temp_voice_channels (guild_id);
