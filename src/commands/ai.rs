//! `/ai`: ask the AI (the recent messages of the channel are sent along as context).
//! `/aiconfig`: turn AI on or off in a server, choose its channels and the bot's provider.

use poise::CreateReply;
use poise::serenity_prelude::{self as serenity, Mentionable};

use crate::ai::chat::{self, Access};
use crate::ai::prompt;
use crate::bot::{Context, Error};
use crate::db;
use crate::db::ai::ReplyMode;
use crate::guild_log::{self, MAX_MESSAGE_CHARS};

use super::{guild_key, reply};

const NOT_CONFIGURED: &str = "AI není na tomto botovi nastavená (v configu chybí provider).";

/// Zeptej se AI (vidí i nedávné zprávy v kanálu).
#[poise::command(slash_command, guild_only)]
pub async fn ai(
    ctx: Context<'_>,
    #[rename = "otázka"]
    #[description = "Otázka pro AI"]
    #[max_length = 1000]
    question: String,
) -> Result<(), Error> {
    let data = ctx.data();
    let Some(ai) = &data.ai else {
        return reply(ctx, NOT_CONFIGURED).await;
    };
    match chat::access(&data.pool, guild_key(ctx)?, ctx.channel_id().get() as i64).await? {
        Access::Off => return reply(ctx, "AI je na tomto serveru vypnutá.").await,
        Access::OtherChannel => return reply(ctx, "AI v tomto kanálu není povolená.").await,
        Access::Allowed { .. } => {}
    }
    if !ai.try_reserve(ctx.channel_id().get()) {
        return reply(ctx, "AI tu právě odpovídala, zkus to za pár sekund.").await;
    }
    // The answer takes longer than Discord's 3 s reply deadline.
    ctx.defer().await?;
    let history = chat::history(ctx.serenity_context(), ctx.channel_id(), None, ai).await?;
    let author = match ctx.author_member().await {
        Some(member) => member.display_name().to_owned(),
        None => ctx.author().display_name().to_owned(),
    };
    let provider = ai.active_provider(&data.pool).await?;
    let (generated, model) = ai
        .generate(&provider, &prompt::build(&history, &author, &question))
        .await?;
    tracing::info!(
        guild_id = ?ctx.guild_id(),
        channel = %ctx.channel_id(),
        provider,
        model,
        finish_reason = generated.finish_reason,
        "AI answered /ai"
    );
    let answer = match generated.text.trim() {
        "" => chat::EMPTY_ANSWER,
        text => text,
    };
    // The question is shown, since Discord only shows that /ai was used.
    for part in prompt::split(&format!("> {question}\n{answer}"), MAX_MESSAGE_CHARS) {
        ctx.send(
            CreateReply::default()
                .content(part)
                .allowed_mentions(serenity::CreateAllowedMentions::new()),
        )
        .await?;
    }
    Ok(())
}

/// Nastavení AI na tomto serveru.
// Permissions and guild_only are inherited by the subcommands.
#[poise::command(
    slash_command,
    category = "admin",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    default_member_permissions = "ADMINISTRATOR",
    subcommands(
        "aiconfig_status",
        "aiconfig_on",
        "aiconfig_off",
        "aiconfig_channel",
        "aiconfig_provider"
    ),
    subcommand_required
)]
pub async fn aiconfig(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Ukáže stav AI na serveru.
#[poise::command(slash_command, rename = "status", category = "admin")]
async fn aiconfig_status(ctx: Context<'_>) -> Result<(), Error> {
    let data = ctx.data();
    let Some(ai) = &data.ai else {
        return reply(ctx, NOT_CONFIGURED).await;
    };
    let guild_id = guild_key(ctx)?;
    let state = if db::ai::enabled(&data.pool, guild_id).await? {
        "zapnutá"
    } else {
        "vypnutá"
    };
    let provider = ai.active_provider(&data.pool).await?;
    let model = ai.model(&provider).unwrap_or("?");
    let channels = db::ai::channels(&data.pool, guild_id).await?;
    let channels = if channels.is_empty() {
        "všechny".to_owned()
    } else {
        channels
            .iter()
            .map(|&(id, mode)| match mode {
                ReplyMode::Mention => format!("<#{id}>"),
                ReplyMode::Sometimes => format!("<#{id}> (občas)"),
                ReplyMode::Always => format!("<#{id}> (vše)"),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    reply(
        ctx,
        &format!(
            "AI: **{state}**\nProvider: `{provider}` (model `{model}`)\nKanály: {channels}\n\
             Režim „občas“: {:.0} % zpráv, nejvýš jedna odpověď za {} s v kanálu.",
            ai.config.auto_reply_chance * 100.0,
            ai.config.min_interval_secs
        ),
    )
    .await
}

/// Zapne AI na serveru.
#[poise::command(slash_command, rename = "on", category = "admin")]
async fn aiconfig_on(ctx: Context<'_>) -> Result<(), Error> {
    db::ai::set_enabled(&ctx.data().pool, guild_key(ctx)?, true).await?;
    guild_log::send(ctx, format!("{} zapnul AI.", ctx.author().mention()));
    let mut content = "AI zapnuta.".to_owned();
    if ctx.data().ai.is_none() {
        content.push_str(" Pozor: ");
        content.push_str(NOT_CONFIGURED);
    }
    reply(ctx, &content).await
}

/// Vypne AI na serveru.
#[poise::command(slash_command, rename = "off", category = "admin")]
async fn aiconfig_off(ctx: Context<'_>) -> Result<(), Error> {
    db::ai::set_enabled(&ctx.data().pool, guild_key(ctx)?, false).await?;
    guild_log::send(ctx, format!("{} vypnul AI.", ctx.author().mention()));
    reply(ctx, "AI vypnuta.").await
}

/// Kanály, kde AI odpovídá (prázdný seznam = všude).
#[poise::command(
    slash_command,
    rename = "channel",
    category = "admin",
    subcommands("aiconfig_channel_add", "aiconfig_channel_remove"),
    subcommand_required
)]
async fn aiconfig_channel(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Povolí AI v kanálu (nebo změní, kdy odpovídá).
#[poise::command(slash_command, rename = "add", category = "admin")]
async fn aiconfig_channel_add(
    ctx: Context<'_>,
    #[rename = "kanál"]
    #[description = "Kanál, kde bude AI odpovídat"]
    #[channel_types("Text", "News", "Voice")]
    channel: serenity::GuildChannel,
    #[rename = "odpovídání"]
    #[description = "Kdy odpovídat (výchozí: jen na zmínku)"]
    mode: Option<ReplyMode>,
) -> Result<(), Error> {
    let mode = mode.unwrap_or(ReplyMode::Mention);
    db::ai::set_channel(
        &ctx.data().pool,
        guild_key(ctx)?,
        channel.id.get() as i64,
        mode,
    )
    .await?;
    let mode = match mode {
        ReplyMode::Mention => "",
        ReplyMode::Sometimes => " (občas odpovídá i bez zmínky)",
        ReplyMode::Always => " (odpovídá na každou zprávu)",
    };
    guild_log::send(
        ctx,
        format!(
            "{} povolil AI v {}{mode}.",
            ctx.author().mention(),
            channel.id.mention()
        ),
    );
    reply(
        ctx,
        &format!("AI povolena v {}{mode}.", channel.id.mention()),
    )
    .await
}

/// Odebere kanál ze seznamu AI kanálů.
#[poise::command(slash_command, rename = "remove", category = "admin")]
async fn aiconfig_channel_remove(
    ctx: Context<'_>,
    #[rename = "kanál"]
    #[description = "Kanál, kde AI přestane odpovídat"]
    #[channel_types("Text", "News", "Voice")]
    channel: serenity::GuildChannel,
) -> Result<(), Error> {
    let pool = &ctx.data().pool;
    let guild_id = guild_key(ctx)?;
    if !db::ai::remove_channel(pool, guild_id, channel.id.get() as i64).await? {
        return reply(
            ctx,
            &format!("Kanál {} není v seznamu AI kanálů.", channel.id.mention()),
        )
        .await;
    }
    guild_log::send(
        ctx,
        format!(
            "{} odebral {} z AI kanálů.",
            ctx.author().mention(),
            channel.id.mention()
        ),
    );
    let mut content = format!("Kanál {} odebrán.", channel.id.mention());
    if db::ai::channels(pool, guild_id).await?.is_empty() {
        content.push_str(" Seznam je prázdný, AI teď odpovídá ve všech kanálech.");
    }
    reply(ctx, &content).await
}

/// Přepne AI providera pro celého bota (jen vlastník bota).
// Owners only: the API keys belong to the bot owner, and the choice applies to every server.
#[poise::command(slash_command, rename = "provider", category = "admin", owners_only)]
async fn aiconfig_provider(
    ctx: Context<'_>,
    #[rename = "název"]
    #[description = "Provider z config.toml (bez názvu vypíše seznam)"]
    #[autocomplete = "autocomplete_provider"]
    name: Option<String>,
) -> Result<(), Error> {
    let data = ctx.data();
    let Some(ai) = &data.ai else {
        return reply(ctx, NOT_CONFIGURED).await;
    };
    let names = ai
        .provider_names()
        .map(|name| format!("`{name}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let Some(name) = name else {
        let active = ai.active_provider(&data.pool).await?;
        return reply(
            ctx,
            &format!("Aktivní provider: `{active}`. Dostupné: {names}."),
        )
        .await;
    };
    let Some(model) = ai.model(&name) else {
        return reply(
            ctx,
            &format!("Provider `{name}` neznám. Dostupné: {names}."),
        )
        .await;
    };
    db::ai::set_provider(&data.pool, &name).await?;
    tracing::info!(provider = name, "AI provider switched");
    reply(
        ctx,
        &format!("AI provider přepnut na `{name}` (model `{model}`) pro všechny servery."),
    )
    .await
}

async fn autocomplete_provider(
    ctx: Context<'_>,
    partial: &str,
) -> serenity::CreateAutocompleteResponse {
    let choices = ctx
        .data()
        .ai
        .iter()
        .flat_map(|ai| ai.provider_names())
        .filter(|name| name.starts_with(partial))
        .map(serenity::AutocompleteChoice::from)
        .collect();
    serenity::CreateAutocompleteResponse::new().set_choices(choices)
}
