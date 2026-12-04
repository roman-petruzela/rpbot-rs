-- Rules are now ordinary embed messages created with /embed and edited in place,
-- so the bot no longer stores rules text, invite URL or embed colour per guild.
ALTER TABLE guild_settings DROP COLUMN rules_text;
ALTER TABLE guild_settings DROP COLUMN invite_url;
ALTER TABLE guild_settings DROP COLUMN embed_color;
