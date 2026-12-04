//! Bot administration commands: `/backup`.

use poise::CreateReply;

use crate::bot::{Context, Error};
use crate::db;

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
