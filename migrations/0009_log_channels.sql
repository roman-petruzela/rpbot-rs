-- Log channels by kind of event. A kind without a row falls back to the guild's general
-- log channel (guild_settings.log_channel_id).
CREATE TABLE log_channels (
    guild_id   INTEGER NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('members', 'messages', 'voice', 'roles', 'commands', 'errors')),
    channel_id INTEGER NOT NULL,
    PRIMARY KEY (guild_id, kind)
) STRICT;
