//! Bot administration commands: `/backup`, `/log`.

use anyhow::Context as _;
use poise::CreateReply;
use poise::serenity_prelude::{self as serenity, Mentionable};

use crate::bot::{Context, Error};
use crate::db::{self, settings::GuildSettings};
use crate::guild_log;

/// Vytvoří zálohu databáze na disku bota.
// Owners only: the database holds data of every server the bot is in, so the file stays
// on disk and is never sent to Discord. Hidden from non-admins in the command list.
#[poise::command(
    slash_command,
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
