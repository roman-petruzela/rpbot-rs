//! Per-guild settings (`guild_settings`).

use sqlx::SqliteExecutor;

/// Settings of one guild; `None` means "not set".
#[derive(Debug, Default, PartialEq)]
pub struct GuildSettings {
    pub log_channel_id: Option<i64>,
    pub auto_role_id: Option<i64>,
    pub voice_trigger_channel_id: Option<i64>,
    pub voice_name_template: Option<String>,
    pub rules_text: Option<String>,
    pub invite_url: Option<String>,
    pub embed_color: Option<i64>,
}

/// Creates the guild's row or fills in the given values; `None` keeps the stored value.
pub async fn merge(
    executor: impl SqliteExecutor<'_>,
    guild_id: i64,
    settings: &GuildSettings,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO guild_settings (guild_id, log_channel_id, auto_role_id,
             voice_trigger_channel_id, voice_name_template, rules_text, invite_url, embed_color)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (guild_id) DO UPDATE SET
             log_channel_id = COALESCE(excluded.log_channel_id, log_channel_id),
             auto_role_id = COALESCE(excluded.auto_role_id, auto_role_id),
             voice_trigger_channel_id =
                 COALESCE(excluded.voice_trigger_channel_id, voice_trigger_channel_id),
             voice_name_template = COALESCE(excluded.voice_name_template, voice_name_template),
             rules_text = COALESCE(excluded.rules_text, rules_text),
             invite_url = COALESCE(excluded.invite_url, invite_url),
             embed_color = COALESCE(excluded.embed_color, embed_color)",
        guild_id,
        settings.log_channel_id,
        settings.auto_role_id,
        settings.voice_trigger_channel_id,
        settings.voice_name_template,
        settings.rules_text,
        settings.invite_url,
        settings.embed_color,
    )
    .execute(executor)
    .await?;
    Ok(())
}
