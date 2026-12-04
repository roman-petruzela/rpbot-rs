//! `/ai`: ask the AI. The recent messages of the channel are sent along as context.

use poise::CreateReply;
use poise::serenity_prelude as serenity;

use crate::ai::{chat, prompt};
use crate::bot::{Context, Error};
use crate::guild_log::MAX_MESSAGE_CHARS;

use super::reply;

/// Zeptej se AI (vidí i nedávné zprávy v kanálu).
#[poise::command(slash_command, guild_only)]
pub async fn ai(
    ctx: Context<'_>,
    #[rename = "otázka"]
    #[description = "Otázka pro AI"]
    #[max_length = 1000]
    question: String,
) -> Result<(), Error> {
    let Some(ai) = &ctx.data().ai else {
        return reply(ctx, "AI není na tomto botovi nastavená.").await;
    };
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
    let provider = &ai.config.default_provider;
    let (generated, model) = ai
        .generate(provider, &prompt::build(&history, &author, &question))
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
