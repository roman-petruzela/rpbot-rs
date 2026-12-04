//! Temporary voice rooms: `/voicerooms` (admin settings). The rooms themselves are handled
//! in `voice_rooms`.

use poise::serenity_prelude::{self as serenity, Mentionable};

use crate::bot::{Context, Error};
use crate::db::settings::{self, GuildSettings};
use crate::guild_log;

/// Dočasné voice místnosti: vstup do spouštěcího kanálu vytvoří místnost.
// Permissions and guild_only are inherited by the subcommands.
#[poise::command(
    slash_command,
    category = "admin",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    default_member_permissions = "ADMINISTRATOR",
    subcommands("voicerooms_show", "voicerooms_set", "voicerooms_off"),
    subcommand_required
)]
pub async fn voicerooms(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Ukáže nastavení dočasných místností.
#[poise::command(slash_command, rename = "show")]
async fn voicerooms_show(ctx: Context<'_>) -> Result<(), Error> {
    let settings = settings::get(&ctx.data().pool, super::guild_key(ctx)?).await?;
    let content = match settings.voice_trigger_channel_id {
        Some(trigger) => format!(
            "Spouštěcí kanál: {}, název místností: `{}`.",
            serenity::ChannelId::new(trigger as u64).mention(),
            settings
                .voice_name_template
                .as_deref()
                .unwrap_or("výchozí (Místnost {name})")
        ),
        None => "Dočasné místnosti jsou vypnuté.".to_owned(),
    };
    super::reply(ctx, &content).await
}

/// Zapne dočasné místnosti.
#[poise::command(
    slash_command,
    rename = "set",
    required_bot_permissions = "MANAGE_CHANNELS | MOVE_MEMBERS"
)]
async fn voicerooms_set(
    ctx: Context<'_>,
    #[rename = "kanál"]
    #[description = "Spouštěcí voice kanál"]
    #[channel_types("Voice")]
    trigger: serenity::GuildChannel,
    #[rename = "název"]
    #[description = "Název místnosti, {name} = jméno člena (např. „Místnost {name}“)"]
    #[max_length = 100]
    template: Option<String>,
) -> Result<(), Error> {
    let settings = GuildSettings {
        voice_trigger_channel_id: Some(trigger.id.get() as i64),
        voice_name_template: template.filter(|template| !template.trim().is_empty()),
        ..Default::default()
    };
    settings::merge(&ctx.data().pool, super::guild_key(ctx)?, &settings).await?;
    tracing::info!(guild_id = ?ctx.guild_id(), trigger = %trigger.id, "voice rooms set");
    guild_log::send(
        ctx,
        format!(
            "{} zapnul dočasné místnosti, spouštěcí kanál {}.",
            ctx.author().mention(),
            trigger.mention()
        ),
    );
    super::reply(
        ctx,
        &format!(
            "Hotovo. Vstup do {} vytvoří dočasnou místnost.",
            trigger.mention()
        ),
    )
    .await
}

/// Vypne dočasné místnosti (existující se smažou, až se vyprázdní).
#[poise::command(slash_command, rename = "off")]
async fn voicerooms_off(ctx: Context<'_>) -> Result<(), Error> {
    settings::clear_voice_trigger(&ctx.data().pool, super::guild_key(ctx)?).await?;
    tracing::info!(guild_id = ?ctx.guild_id(), "voice rooms unset");
    guild_log::send(
        ctx,
        format!("{} vypnul dočasné místnosti.", ctx.author().mention()),
    );
    super::reply(ctx, "Dočasné místnosti vypnuty.").await
}
