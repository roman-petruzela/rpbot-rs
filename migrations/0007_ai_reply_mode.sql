-- AI channels: auto_reply (0/1) becomes reply_mode, which also has "always".
ALTER TABLE ai_channels
    -- 0: only when mentioned or replied to, 1: also unprompted with probability
    -- ai.auto_reply_chance, 2: every message.
    ADD COLUMN reply_mode INTEGER NOT NULL DEFAULT 0 CHECK (reply_mode IN (0, 1, 2));
UPDATE ai_channels SET reply_mode = auto_reply;
ALTER TABLE ai_channels DROP COLUMN auto_reply;
