//! Fun commands: `/pero`, `/mince`, `/random`, `/8ball`.

use poise::CreateReply;
use poise::serenity_prelude as serenity;

use crate::bot::{Context, Error};
use crate::db;

/// Změří ti ho.
#[poise::command(slash_command)]
pub async fn pero(ctx: Context<'_>) -> Result<(), Error> {
    let size: u8 = rand::random_range(1..=30);
    ctx.say(format!("Tvoje velikost je {size} cm")).await?;
    Ok(())
}

/// Hodí mincí.
#[poise::command(slash_command)]
pub async fn mince(ctx: Context<'_>) -> Result<(), Error> {
    let side = if rand::random_bool(0.5) {
        "Orel"
    } else {
        "Panna"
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
    ctx.say(format!("Padlo číslo: **{number}**")).await?;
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
    let answer = db::eight_ball::random(&ctx.data().pool)
        .await?
        .unwrap_or_else(|| "Nemám žádné odpovědi.".to_owned());
    say_quietly(ctx, format!("Otázka: {otázka}\n8ball: **{answer}**")).await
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
    use super::bounds;

    #[test]
    fn random_bounds() {
        assert_eq!(bounds(None, None), (0, 100));
        assert_eq!(bounds(Some(10), None), (0, 10));
        assert_eq!(bounds(None, Some(-5)), (-5, 0));
        assert_eq!(bounds(Some(9), Some(3)), (3, 9));
        assert_eq!(bounds(Some(4), Some(4)), (4, 4));
    }
}
