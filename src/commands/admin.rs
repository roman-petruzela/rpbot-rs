//! Bot administration commands: `/backup`, `/log`, `/channel`.
//!
//! Every command here has `category = "admin"`, which exempts it from the channel allowlist.

use anyhow::Context as _;
use poise::CreateReply;
use poise::serenity_prelude::{self as serenity, Mentionable};

use crate::bot::{Context, Error, channel_mentions};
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
