//! Slash commands, grouped by feature area.

mod admin;
mod ai;
mod autorole;
mod core;
mod embed;
mod fun;
mod music;
mod voice;

use anyhow::Context as _;
use poise::CreateReply;
use poise::serenity_prelude as serenity;

use crate::bot::{Context, Data, Error};
use crate::i18n::{Lang, t};

/// Every command the bot registers.
pub fn all() -> Vec<poise::Command<Data, Error>> {
    vec![
        core::ping(),
        core::status(),
        admin::backup(),
        admin::log(),
        admin::channel(),
        admin::roleall(),
        admin::restart(),
        admin::shutdown(),
        admin::language(),
        autorole::autorole(),
        embed::embed(),
        embed::edit_embed(),
        fun::pero(),
        fun::mince(),
        fun::random(),
        fun::eight_ball(),
        fun::quote(),
        fun::jumpscare(),
        ai::ai(),
        ai::aiconfig(),
        music::play(),
        music::queue(),
        music::nowplaying(),
        music::pause(),
        music::resume(),
        music::skip(),
        music::stop(),
        voice::voicerooms(),
        voice::voice(),
    ]
}

/// Why the bot cannot give `role` to members, or `None` if it can.
async fn role_problem(
    ctx: Context<'_>,
    guild_id: serenity::GuildId,
    role: &serenity::Role,
    lang: Lang,
) -> Result<Option<String>, Error> {
    if role.managed || role.id.get() == guild_id.get() {
        return Ok(Some(t!(lang, "role.managed")));
    }
    let bot_id = ctx.cache().current_user().id;
    let bot_member = guild_id.member(ctx, bot_id).await?;
    let bot_top = {
        let guild = ctx.guild().context("guild is not cached")?;
        bot_member
            .roles
            .iter()
            .filter_map(|id| guild.roles.get(id))
            .map(|role| role.position)
            .max()
            .unwrap_or(0)
    };
    Ok((role.position >= bot_top).then(|| t!(lang, "role.too_high")))
}

/// Ephemeral text reply.
async fn reply(ctx: Context<'_>, content: &str) -> Result<(), Error> {
    ctx.send(CreateReply::default().content(content).ephemeral(true))
        .await?;
    Ok(())
}

/// The command's guild id as stored in the database (guild-only commands).
fn guild_key(ctx: Context<'_>) -> Result<i64, Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    Ok(guild_id.get() as i64)
}
