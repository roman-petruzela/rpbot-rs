-- Language of the bot's replies and log messages per guild ('cs' or 'en').
-- NULL means "not chosen": the guild's preferred locale decides. Existing guilds keep Czech.
ALTER TABLE guild_settings
    ADD COLUMN language TEXT CHECK (language IN ('cs', 'en'));
UPDATE guild_settings SET language = 'cs';
