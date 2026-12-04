-- AI: per-guild switch and channels, and the provider chosen by the bot owner.
ALTER TABLE guild_settings
    ADD COLUMN ai_enabled INTEGER NOT NULL DEFAULT 0 CHECK (ai_enabled IN (0, 1));

-- Channels where AI may answer; no rows means every channel.
CREATE TABLE ai_channels (
    guild_id   INTEGER NOT NULL,
    channel_id INTEGER NOT NULL,
    -- 1: the bot also answers unprompted, with probability ai.auto_reply_chance.
    auto_reply INTEGER NOT NULL DEFAULT 0 CHECK (auto_reply IN (0, 1)),
    PRIMARY KEY (guild_id, channel_id)
) STRICT;

-- Settings of the whole bot, a single row.
CREATE TABLE bot_settings (
    id          INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    -- Name of an [ai.providers.*] section; NULL or an unknown name means ai.default_provider.
    ai_provider TEXT
) STRICT;
