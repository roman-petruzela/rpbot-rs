//! `/autorole`: role every new member gets automatically (see `events::auto_role`).

use anyhow::Context as _;
use poise::serenity_prelude::{self as serenity, Mentionable};

use crate::bot::{Context, Error};
use crate::db::settings::{self, GuildSettings};
use crate::guild_log;
use crate::i18n::{self, t};

/// Role, kterou automaticky dostane každý nový člen.
// Permissions and guild_only are inherited by the subcommands.
#[poise::command(
    slash_command,
    category = "admin",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    default_member_permissions = "ADMINISTRATOR",
    subcommands("autorole_show", "autorole_set", "autorole_off"),
    subcommand_required
)]
pub async fn autorole(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Ukáže nastavenou auto-roli.
#[poise::command(slash_command, rename = "show")]
async fn autorole_show(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = super::guild_key(ctx)?;
    let lang = i18n::lang(ctx).await;
    let content = match settings::get(&ctx.data().pool, guild_id)
        .await?
        .auto_role_id
    {
        Some(role) => t!(
            lang,
            "autorole.show",
            role = serenity::RoleId::new(role as u64).mention()
        ),
        None => t!(lang, "autorole.none"),
    };
    super::reply(ctx, &content).await
}

/// Nastaví auto-roli.
#[poise::command(
    slash_command,
    rename = "set",
    required_bot_permissions = "MANAGE_ROLES"
)]
async fn autorole_set(
    ctx: Context<'_>,
    #[description = "Role pro nové členy"] role: serenity::Role,
) -> Result<(), Error> {
    let guild = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let lang = i18n::lang(ctx).await;
    if let Some(problem) = super::role_problem(ctx, guild, &role, lang).await? {
        return super::reply(ctx, &problem).await;
    }
    let settings = GuildSettings {
        auto_role_id: Some(role.id.get() as i64),
        ..Default::default()
    };
    settings::merge(&ctx.data().pool, guild.get() as i64, &settings).await?;
    tracing::info!(guild_id = %guild, role = %role.id, "auto-role set");
    guild_log::send(
        ctx,
        t!(
            lang,
            "autorole.log_set",
            user = ctx.author().mention(),
            role = role.mention()
        ),
    );
    super::reply(ctx, &t!(lang, "autorole.set", role = role.mention())).await
}

/// Vypne auto-roli.
#[poise::command(slash_command, rename = "off")]
async fn autorole_off(ctx: Context<'_>) -> Result<(), Error> {
    settings::clear_auto_role(&ctx.data().pool, super::guild_key(ctx)?).await?;
    tracing::info!(guild_id = ?ctx.guild_id(), "auto-role unset");
    let lang = i18n::lang(ctx).await;
    guild_log::send(
        ctx,
        t!(lang, "autorole.log_off", user = ctx.author().mention()),
    );
    super::reply(ctx, &t!(lang, "autorole.off")).await
}
