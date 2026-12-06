//! Fun commands: `/pero`, `/mince`, `/random`, `/8ball`, `/quote`, `/jumpscare`.

use poise::CreateReply;
use poise::serenity_prelude::{self as serenity, Mentionable};

use crate::bot::{Context, Error};
use crate::db;
use crate::i18n::{self, Lang, t};

/// Přehraje zvuk členovi ve voice kanálu.
#[poise::command(slash_command, guild_only)]
pub async fn jumpscare(
    ctx: Context<'_>,
    #[rename = "člen"]
    #[description = "Komu ho přehrát"]
    member: serenity::Member,
) -> Result<(), Error> {
    let lang = i18n::lang(ctx).await;
    let music = &ctx.data().music;
    let Some(sound) = music.config().jumpscare_sound.clone() else {
        return super::reply(ctx, &t!(lang, "jumpscare.not_configured")).await;
    };
    let channel = ctx
        .guild()
        .and_then(|guild| guild.voice_states.get(&member.user.id)?.channel_id);
    let Some(channel) = channel else {
        let text = t!(
            lang,
            "jumpscare.not_in_voice",
            member = member.display_name()
        );
        return super::reply(ctx, &text).await;
    };
    if music.songbird().get(member.guild_id).is_some() {
        return super::reply(ctx, &t!(lang, "jumpscare.busy")).await;
    }
    if let Some(problem) = super::music::voice_permission_problem(ctx, lang, channel) {
        return super::reply(ctx, &problem).await;
    }
    if !tokio::fs::try_exists(&sound).await.unwrap_or(false) {
        tracing::warn!(path = %sound.display(), "jumpscare sound not found");
        return super::reply(ctx, &t!(lang, "jumpscare.file_missing")).await;
    }
    // Joining and playing take longer than Discord's 3 s reply deadline.
    ctx.defer_ephemeral().await?;
    if let Err(err) = music.jumpscare(member.guild_id, channel, sound).await {
        tracing::warn!(guild = %member.guild_id, %channel, "jumpscare failed: {err:#}");
        return super::reply(ctx, &t!(lang, "jumpscare.cannot_join")).await;
    }
    super::reply(
        ctx,
        &t!(lang, "jumpscare.done", member = member.display_name()),
    )
    .await
}

/// Změří ti ho.
#[poise::command(slash_command)]
pub async fn pero(ctx: Context<'_>) -> Result<(), Error> {
    let size: u8 = rand::random_range(1..=30);
    ctx.say(t!(i18n::lang(ctx).await, "pero.result", size = size))
        .await?;
    Ok(())
}

/// Hodí mincí.
#[poise::command(slash_command)]
pub async fn mince(ctx: Context<'_>) -> Result<(), Error> {
    let lang = i18n::lang(ctx).await;
    let side = if rand::random_bool(0.5) {
        t!(lang, "coin.heads")
    } else {
        t!(lang, "coin.tails")
    };
    ctx.say(format!("**{side}**")).await?;
    Ok(())
}

/// Náhodné číslo (bez čísel 0–100, s jedním 0–N).
#[poise::command(slash_command)]
pub async fn random(
    ctx: Context<'_>,
    #[description = "První mez (jen jedno číslo = 0 až toto číslo)"] od: Option<i64>,
    #[description = "Druhá mez"]
    #[rename = "do"]
    until: Option<i64>,
) -> Result<(), Error> {
    let (low, high) = bounds(od, until);
    let number = rand::random_range(low..=high);
    ctx.say(t!(i18n::lang(ctx).await, "random.result", number = number))
        .await?;
    Ok(())
}

/// Zeptej se magické koule.
#[poise::command(slash_command, rename = "8ball")]
pub async fn eight_ball(
    ctx: Context<'_>,
    #[description = "Otázka"]
    #[max_length = 500]
    otázka: String,
) -> Result<(), Error> {
    let lang = i18n::lang(ctx).await;
    let answer = db::eight_ball::random(&ctx.data().pool)
        .await?
        .unwrap_or_else(|| t!(lang, "eightball.no_answers"));
    say_quietly(
        ctx,
        t!(lang, "eightball.result", question = otázka, answer = answer),
    )
    .await
}

/// Hlášky serveru.
#[poise::command(
    slash_command,
    guild_only,
    subcommands("quote_add", "quote_random"),
    subcommand_required
)]
pub async fn quote(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Uloží hlášku.
#[poise::command(slash_command, rename = "add")]
async fn quote_add(
    ctx: Context<'_>,
    #[description = "Hláška"]
    #[max_length = 500]
    hláška: String,
    #[description = "Kdo to řekl (výchozí: ty)"]
    #[max_length = 100]
    autor: Option<String>,
) -> Result<(), Error> {
    let lang = i18n::lang(ctx).await;
    let text = hláška.trim().trim_matches('"').trim();
    if text.is_empty() {
        return super::reply(ctx, &t!(lang, "quote.empty")).await;
    }
    let author = match autor.as_deref().map(str::trim) {
        Some(author) if !author.is_empty() => author.to_owned(),
        _ => ctx.author().mention().to_string(),
    };
    let added = db::quotes::add(
        &ctx.data().pool,
        super::guild_key(ctx)?,
        text,
        &author,
        Some(ctx.author().id.get() as i64),
    )
    .await?;
    if !added {
        return super::reply(ctx, &t!(lang, "quote.exists")).await;
    }
    ctx.say(t!(lang, "quote.saved")).await?;
    Ok(())
}

/// Náhodná hláška.
#[poise::command(slash_command, rename = "random")]
async fn quote_random(ctx: Context<'_>) -> Result<(), Error> {
    let lang = i18n::lang(ctx).await;
    match db::quotes::random(&ctx.data().pool, super::guild_key(ctx)?).await? {
        Some((text, author)) => say_quietly(ctx, format_quote(lang, &text, &author)).await,
        None => super::reply(ctx, &t!(lang, "quote.none")).await,
    }
}

/// `Legendy praví: "text" – author`; imported quotes may have no author.
fn format_quote(lang: Lang, text: &str, author: &str) -> String {
    if author.is_empty() {
        t!(lang, "quote.format", text = text)
    } else {
        t!(lang, "quote.format_author", text = text, author = author)
    }
}

/// Public reply that never pings: it repeats text written by members.
async fn say_quietly(ctx: Context<'_>, content: String) -> Result<(), Error> {
    ctx.send(
        CreateReply::default()
            .content(content)
            .allowed_mentions(serenity::CreateAllowedMentions::new()),
    )
    .await?;
    Ok(())
}

/// Inclusive range for `/random`: none = 0–100, one = 0–N, two = in any order.
fn bounds(first: Option<i64>, second: Option<i64>) -> (i64, i64) {
    let (a, b) = match (first, second) {
        (None, None) => (0, 100),
        (Some(n), None) | (None, Some(n)) => (0, n),
        (Some(a), Some(b)) => (a, b),
    };
    (a.min(b), a.max(b))
}

#[cfg(test)]
mod tests {
    use super::{Lang, bounds, format_quote};

    #[test]
    fn random_bounds() {
        assert_eq!(bounds(None, None), (0, 100));
        assert_eq!(bounds(Some(10), None), (0, 10));
        assert_eq!(bounds(None, Some(-5)), (-5, 0));
        assert_eq!(bounds(Some(9), Some(3)), (3, 9));
        assert_eq!(bounds(Some(4), Some(4)), (4, 4));
    }

    #[test]
    fn quote_format() {
        assert_eq!(format_quote(Lang::Cs, "q", "a"), "Legendy praví: \"q\" – a");
        assert_eq!(format_quote(Lang::Cs, "q", ""), "Legendy praví: \"q\"");
        assert_eq!(format_quote(Lang::En, "q", "a"), "Legends say: \"q\" – a");
    }
}
