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
use crate::i18n::{self, t};

use super::{guild_key, reply};

/// Zeptej se AI (vidí i nedávné zprávy v kanálu).
#[poise::command(slash_command, guild_only)]
pub async fn ai(
    ctx: Context<'_>,
    #[rename = "otázka"]
    #[description = "Otázka pro AI"]
    #[max_length = 1000]
    question: String,
) -> Result<(), Error> {
    let lang = i18n::lang(ctx).await;
    let data = ctx.data();
    let Some(ai) = &data.ai else {
        return reply(ctx, &t!(lang, "ai.not_configured")).await;
    };
    match chat::access(&data.pool, guild_key(ctx)?, ctx.channel_id().get() as i64).await? {
        Access::Off => return reply(ctx, &t!(lang, "ai.off")).await,
        Access::OtherChannel => return reply(ctx, &t!(lang, "ai.other_channel")).await,
        Access::Allowed { .. } => {}
    }
    if !ai.try_reserve(ctx.channel_id().get()) {
        return reply(ctx, &t!(lang, "ai.busy")).await;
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
        .generate(
            &provider,
            &prompt::build(lang, &history, &author, &question),
        )
        .await?;
    tracing::info!(
        guild_id = ?ctx.guild_id(),
        channel = %ctx.channel_id(),
        provider,
        model,
        finish_reason = generated.finish_reason,
        "AI answered /ai"
    );
    let empty = t!(lang, "ai.empty_answer");
    let answer = match generated.text.trim() {
        "" => empty.as_str(),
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
    let lang = i18n::lang(ctx).await;
    let data = ctx.data();
    let Some(ai) = &data.ai else {
        return reply(ctx, &t!(lang, "ai.not_configured")).await;
    };
    let guild_id = guild_key(ctx)?;
    let state = if db::ai::enabled(&data.pool, guild_id).await? {
        t!(lang, "ai.state_on")
    } else {
        t!(lang, "ai.state_off")
    };
    let provider = ai.active_provider(&data.pool).await?;
    let model = ai.model(&provider).unwrap_or("?");
    let channels = db::ai::channels(&data.pool, guild_id).await?;
    let channels = if channels.is_empty() {
        t!(lang, "ai.all_channels")
    } else {
        channels
            .iter()
            .map(|&(id, mode)| match mode {
                ReplyMode::Mention => format!("<#{id}>"),
                ReplyMode::Sometimes => format!("<#{id}> {}", t!(lang, "ai.mode_sometimes_short")),
                ReplyMode::Always => format!("<#{id}> {}", t!(lang, "ai.mode_always_short")),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    reply(
        ctx,
        &t!(
            lang,
            "ai.status",
            state = state,
            provider = provider,
            model = model,
            channels = channels,
            chance = format!("{:.0}", ai.config.auto_reply_chance * 100.0),
            interval = ai.config.min_interval_secs
        ),
    )
    .await
}

/// Zapne AI na serveru.
#[poise::command(slash_command, rename = "on", category = "admin")]
async fn aiconfig_on(ctx: Context<'_>) -> Result<(), Error> {
    db::ai::set_enabled(&ctx.data().pool, guild_key(ctx)?, true).await?;
    let lang = i18n::lang(ctx).await;
    guild_log::send(ctx, t!(lang, "ai.log_on", user = ctx.author().mention()));
    let mut content = t!(lang, "ai.on");
    if ctx.data().ai.is_none() {
        content.push(' ');
        content.push_str(&t!(
            lang,
            "ai.on_warning",
            reason = t!(lang, "ai.not_configured")
        ));
    }
    reply(ctx, &content).await
}

/// Vypne AI na serveru.
#[poise::command(slash_command, rename = "off", category = "admin")]
async fn aiconfig_off(ctx: Context<'_>) -> Result<(), Error> {
    db::ai::set_enabled(&ctx.data().pool, guild_key(ctx)?, false).await?;
    let lang = i18n::lang(ctx).await;
    guild_log::send(ctx, t!(lang, "ai.log_off", user = ctx.author().mention()));
    reply(ctx, &t!(lang, "ai.off_done")).await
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
    let lang = i18n::lang(ctx).await;
    let mode = mode.unwrap_or(ReplyMode::Mention);
    db::ai::set_channel(
        &ctx.data().pool,
        guild_key(ctx)?,
        channel.id.get() as i64,
        mode,
    )
    .await?;
    let mode = match mode {
        ReplyMode::Mention => String::new(),
        ReplyMode::Sometimes => format!(" {}", t!(lang, "ai.mode_sometimes")),
        ReplyMode::Always => format!(" {}", t!(lang, "ai.mode_always")),
    };
    guild_log::send(
        ctx,
        t!(
            lang,
            "ai.log_channel_added",
            user = ctx.author().mention(),
            channel = channel.id.mention(),
            mode = mode
        ),
    );
    reply(
        ctx,
        &t!(
            lang,
            "ai.channel_added",
            channel = channel.id.mention(),
            mode = mode
        ),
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
    let lang = i18n::lang(ctx).await;
    let pool = &ctx.data().pool;
    let guild_id = guild_key(ctx)?;
    if !db::ai::remove_channel(pool, guild_id, channel.id.get() as i64).await? {
        return reply(
            ctx,
            &t!(lang, "ai.channel_missing", channel = channel.id.mention()),
        )
        .await;
    }
    guild_log::send(
        ctx,
        t!(
            lang,
            "ai.log_channel_removed",
            user = ctx.author().mention(),
            channel = channel.id.mention()
        ),
    );
    let mut content = t!(lang, "ai.channel_removed", channel = channel.id.mention());
    if db::ai::channels(pool, guild_id).await?.is_empty() {
        content.push(' ');
        content.push_str(&t!(lang, "ai.channels_now_empty"));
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
    let lang = i18n::lang(ctx).await;
    let data = ctx.data();
    let Some(ai) = &data.ai else {
        return reply(ctx, &t!(lang, "ai.not_configured")).await;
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
            &t!(lang, "ai.provider_active", active = active, names = names),
        )
        .await;
    };
    let Some(model) = ai.model(&name) else {
        return reply(
            ctx,
            &t!(lang, "ai.provider_unknown", name = name, names = names),
        )
        .await;
    };
    db::ai::set_provider(&data.pool, &name).await?;
    tracing::info!(provider = name, "AI provider switched");
    reply(
        ctx,
        &t!(lang, "ai.provider_switched", name = name, model = model),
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
