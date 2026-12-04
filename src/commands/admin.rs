//! Bot administration commands: `/backup`, `/log`, `/channel`, `/roleall`, `/restart`, `/shutdown`.
//!
//! Every command here has `category = "admin"`, which exempts it from the channel allowlist.

use anyhow::Context as _;
use poise::CreateReply;
use poise::serenity_prelude::{self as serenity, Mentionable};

use crate::bot::{self, Context, Error, channel_mentions};
use crate::db::{self, channels, settings::GuildSettings};
use crate::guild_log;

/// Vytvoří zálohu databáze na disku bota.
// Owners only: the database holds data of every server the bot is in, so the file stays
// on disk and is never sent to Discord. Hidden from non-admins in the command list.
#[poise::command(
    slash_command,
    category = "admin",
    owners_only,
    default_member_permissions = "ADMINISTRATOR"
)]
pub async fn backup(ctx: Context<'_>) -> Result<(), Error> {
    // VACUUM INTO can take longer than Discord's 3 s reply deadline on slow storage.
    ctx.defer_ephemeral().await?;
    let data = ctx.data();
    let (path, size) = db::backup(&data.pool, &data.backup_dir).await?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let content = format!(
        "Záloha uložena: `{name}` ({:.1} MiB)",
        size as f64 / (1024.0 * 1024.0)
    );
    ctx.send(CreateReply::default().content(content).ephemeral(true))
        .await?;
    Ok(())
}

/// Nastaví kanál pro logy bota (bez argumentu tento kanál).
#[poise::command(
    slash_command,
    category = "admin",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    default_member_permissions = "ADMINISTRATOR"
)]
pub async fn log(
    ctx: Context<'_>,
    #[rename = "kanál"]
    #[description = "Kanál pro logy"]
    #[channel_types("Text", "News")]
    channel: Option<serenity::GuildChannel>,
) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let channel_id = channel.map_or(ctx.channel_id(), |channel| channel.id);
    let settings = GuildSettings {
        log_channel_id: Some(channel_id.get() as i64),
        ..Default::default()
    };
    db::settings::merge(&ctx.data().pool, guild_id.get() as i64, &settings).await?;
    tracing::info!(%guild_id, %channel_id, "log channel set");
    ctx.send(
        CreateReply::default()
            .content(format!(
                "Logovací kanál nastaven na {}.",
                channel_id.mention()
            ))
            .ephemeral(true),
    )
    .await?;
    guild_log::send(
        ctx,
        format!(
            "Logovací kanál nastavil {} na {}.",
            ctx.author().mention(),
            channel_id.mention()
        ),
    );
    Ok(())
}

/// Kanály, ve kterých fungují příkazy bota (prázdný seznam = všude).
// Permissions and guild_only are inherited by the subcommands.
#[poise::command(
    slash_command,
    category = "admin",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    default_member_permissions = "ADMINISTRATOR",
    subcommands("channel_add", "channel_remove", "channel_list"),
    subcommand_required
)]
pub async fn channel(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Povolí příkazy bota v kanálu.
#[poise::command(slash_command, rename = "add", category = "admin")]
async fn channel_add(
    ctx: Context<'_>,
    #[rename = "kanál"]
    #[description = "Kanál, kde budou příkazy fungovat"]
    #[channel_types("Text", "News", "Voice")]
    channel: serenity::GuildChannel,
) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let added = channels::add(
        &ctx.data().pool,
        guild_id.get() as i64,
        channel.id.get() as i64,
    )
    .await?;
    let content = if added {
        guild_log::send(
            ctx,
            format!(
                "{} povolil příkazy v {}.",
                ctx.author().mention(),
                channel.id.mention()
            ),
        );
        format!("Příkazy bota teď fungují v {}.", channel.id.mention())
    } else {
        format!("Kanál {} už je povolený.", channel.id.mention())
    };
    ctx.send(CreateReply::default().content(content).ephemeral(true))
        .await?;
    Ok(())
}

/// Odebere kanál ze seznamu povolených.
#[poise::command(slash_command, rename = "remove", category = "admin")]
async fn channel_remove(
    ctx: Context<'_>,
    #[rename = "kanál"]
    #[description = "Kanál, kde příkazy přestanou fungovat"]
    #[channel_types("Text", "News", "Voice")]
    channel: serenity::GuildChannel,
) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let pool = &ctx.data().pool;
    let removed = channels::remove(pool, guild_id.get() as i64, channel.id.get() as i64).await?;
    let mut content = if removed {
        guild_log::send(
            ctx,
            format!(
                "{} odebral {} z povolených kanálů.",
                ctx.author().mention(),
                channel.id.mention()
            ),
        );
        format!("Kanál {} odebrán.", channel.id.mention())
    } else {
        format!("Kanál {} není v seznamu povolených.", channel.id.mention())
    };
    if removed
        && channels::list(pool, guild_id.get() as i64)
            .await?
            .is_empty()
    {
        content.push_str(" Seznam je prázdný, příkazy teď fungují ve všech kanálech.");
    }
    ctx.send(CreateReply::default().content(content).ephemeral(true))
        .await?;
    Ok(())
}

/// Vypíše kanály, ve kterých fungují příkazy bota.
#[poise::command(slash_command, rename = "list", category = "admin")]
async fn channel_list(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    let ids = channels::list(&ctx.data().pool, guild_id.get() as i64).await?;
    let content = if ids.is_empty() {
        "Seznam povolených kanálů je prázdný, příkazy fungují ve všech kanálech.".to_owned()
    } else {
        format!("Povolené kanály: {}.", channel_mentions(&ids))
    };
    ctx.send(CreateReply::default().content(content).ephemeral(true))
        .await?;
    Ok(())
}

/// Discord's page size limit for listing guild members.
const MEMBERS_PAGE: u64 = 1000;

/// Přidá roli všem členům serveru (kromě botů).
// Lists members over HTTP page by page instead of the GUILD_MEMBERS gateway intent, so no
// member cache is kept. The endpoint still needs "Server Members Intent" in the Developer Portal.
// shortcut: no guard against two runs at once (the second one only skips); add one if it hurts.
#[poise::command(
    slash_command,
    category = "admin",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    default_member_permissions = "ADMINISTRATOR",
    required_bot_permissions = "MANAGE_ROLES"
)]
pub async fn roleall(
    ctx: Context<'_>,
    #[description = "Role, kterou dostanou všichni členové"] role: serenity::Role,
) -> Result<(), Error> {
    let guild_id = ctx
        .guild_id()
        .context("guild-only command without a guild")?;
    // Assigning roles takes long on big servers, Discord's reply deadline is 3 s.
    ctx.defer_ephemeral().await?;
    if role.managed || role.id.get() == guild_id.get() {
        return reply(
            ctx,
            "Tuto roli nelze přidělit (spravuje ji integrace, nebo je to @everyone).",
        )
        .await;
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
    if role.position >= bot_top {
        return reply(
            ctx,
            "Tuto roli nemohu přidělit: je stejně vysoko nebo výš než moje nejvyšší role.",
        )
        .await;
    }

    let reason = format!("/roleall by {}", ctx.author().name);
    let (mut added, mut skipped, mut failed) = (0, 0, 0);
    let mut after = None;
    loop {
        let page = match guild_id.members(ctx, Some(MEMBERS_PAGE), after).await {
            Ok(page) => page,
            Err(err) if after.is_none() && is_forbidden(&err) => {
                tracing::warn!(%guild_id, "cannot list members: {err}");
                return reply(
                    ctx,
                    "Nemohu načíst seznam členů. Zapni „Server Members Intent“ v Discord Developer Portalu (Bot → Privileged Gateway Intents).",
                )
                .await;
            }
            Err(err) => return Err(err.into()),
        };
        let full_page = page.len() as u64 == MEMBERS_PAGE;
        after = page.last().map(|member| member.user.id);
        for member in page {
            if member.user.bot {
                continue;
            }
            if member.roles.contains(&role.id) {
                skipped += 1;
                continue;
            }
            // Rate limits are handled by serenity, it waits instead of failing.
            match ctx
                .http()
                .add_member_role(guild_id, member.user.id, role.id, Some(&reason))
                .await
            {
                Ok(()) => added += 1,
                Err(err) => {
                    failed += 1;
                    tracing::warn!(%guild_id, user = %member.user.id, "cannot add role: {err}");
                }
            }
        }
        if !full_page {
            break;
        }
    }

    let summary = format!("Přidáno: **{added}**, už měli: **{skipped}**, neúspěšné: **{failed}**.");
    tracing::info!(%guild_id, role = %role.id, added, skipped, failed, "roleall finished");
    guild_log::send(
        ctx,
        format!(
            "{} přidal roli {} všem členům. {summary}",
            ctx.author().mention(),
            role.mention()
        ),
    );
    // After 15 minutes the interaction token expires; the result is still in the log channel.
    reply(ctx, &format!("Hotovo. {summary}")).await
}

fn is_forbidden(err: &serenity::Error) -> bool {
    matches!(err, serenity::Error::Http(http) if http.status_code() == Some(serenity::StatusCode::FORBIDDEN))
}

async fn reply(ctx: Context<'_>, content: &str) -> Result<(), Error> {
    ctx.send(CreateReply::default().content(content).ephemeral(true))
        .await?;
    Ok(())
}

/// Restartuje bota.
// Owners only: the bot may be in several servers. The process exits with code 75 and the
// service manager starts it again (instead of the Python bot's `os.execv`).
#[poise::command(
    slash_command,
    category = "admin",
    owners_only,
    default_member_permissions = "ADMINISTRATOR"
)]
pub async fn restart(ctx: Context<'_>) -> Result<(), Error> {
    stop(ctx, true).await
}

/// Vypne bota.
#[poise::command(
    slash_command,
    category = "admin",
    owners_only,
    default_member_permissions = "ADMINISTRATOR"
)]
pub async fn shutdown(ctx: Context<'_>) -> Result<(), Error> {
    stop(ctx, false).await
}

async fn stop(ctx: Context<'_>, restart: bool) -> Result<(), Error> {
    let (reply_text, log_text) = if restart {
        ("Restartuji bota…", "Restart vyžádal")
    } else {
        ("Vypínám bota…", "Vypnutí vyžádal")
    };
    tracing::info!(user = %ctx.author().name, restart, "shutdown requested by command");
    reply(ctx, reply_text).await?;
    // Awaited: the process exits right after the disconnect.
    guild_log::send_now(ctx, &format!("{log_text} {}.", ctx.author().mention())).await;
    bot::shut_down(ctx, restart).await;
    Ok(())
}
