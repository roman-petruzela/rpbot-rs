-- Initial schema: per-guild settings, channel allowlist, quotes and shared 8ball answers.
-- Discord IDs (snowflakes) are stored as INTEGER (i64); they fit, the top bit is never set.

CREATE TABLE guild_settings (
    guild_id                 INTEGER PRIMARY KEY NOT NULL,
    log_channel_id           INTEGER,
    auto_role_id             INTEGER,
    voice_trigger_channel_id INTEGER,
    -- Name of temporary voice rooms, `{name}` is replaced with the member's display name.
    voice_name_template      TEXT,
    rules_text               TEXT,
    invite_url               TEXT,
    -- RGB colour as an integer (0xRRGGBB), the form Discord embeds use.
    embed_color              INTEGER
) STRICT;

CREATE TABLE allowed_channels (
    guild_id   INTEGER NOT NULL,
    channel_id INTEGER NOT NULL,
    PRIMARY KEY (guild_id, channel_id)
) STRICT;

CREATE TABLE quotes (
    id         INTEGER PRIMARY KEY NOT NULL,
    guild_id   INTEGER NOT NULL,
    text       TEXT NOT NULL,
    -- Free text (a name or a mention); empty when unknown.
    author     TEXT NOT NULL DEFAULT '',
    -- Discord user who added the quote; NULL for imported quotes.
    added_by   INTEGER,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    -- Also makes the legacy import idempotent.
    UNIQUE (guild_id, text, author)
) STRICT;

-- Shared by all guilds.
CREATE TABLE eight_ball_answers (
    id   INTEGER PRIMARY KEY NOT NULL,
    text TEXT NOT NULL UNIQUE
) STRICT;
