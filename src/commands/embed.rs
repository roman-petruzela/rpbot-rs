//! Embed messages for rules, announcements and similar: `/embed` sends one,
//! the "Upravit embed" message context menu edits it in place.
//!
//! The message itself is the storage, nothing is kept in the database.

use std::time::Duration;

use poise::CreateReply;
use poise::serenity_prelude::{self as serenity, Mentionable};

use crate::bot::{ApplicationContext, Error};
use crate::guild_log;
use crate::i18n::{self, Lang, t};

/// Interaction tokens expire after 15 minutes, a later submit could not be answered anyway.
const MODAL_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, poise::Modal)]
#[name = "Embed"]
struct EmbedModal {
    #[name = "Titulek"]
    #[max_length = 256]
    title: Option<String>,
    #[name = "Text"]
    #[paragraph]
    #[max_length = 4000]
    text: String,
    #[name = "Barva (#RRGGBB)"]
    #[placeholder = "#5865F2"]
    #[max_length = 7]
    color: Option<String>,
}

/// Pošle zprávu s embedem (pravidla, oznámení…).
#[poise::command(
    slash_command,
    category = "admin",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    default_member_permissions = "ADMINISTRATOR",
    required_bot_permissions = "SEND_MESSAGES | EMBED_LINKS | ATTACH_FILES"
)]
pub async fn embed(
    ctx: ApplicationContext<'_>,
    #[rename = "kanál"]
    #[description = "Kam embed poslat (bez argumentu sem)"]
    #[channel_types("Text", "News")]
    channel: Option<serenity::GuildChannel>,
    #[rename = "obrázek"]
    #[description = "Obrázek nebo GIF v embedu"]
    image: Option<serenity::Attachment>,
) -> Result<(), Error> {
    let is_image = |image: &serenity::Attachment| {
        image
            .content_type
            .as_deref()
            .is_some_and(|kind| kind.starts_with("image/"))
    };
    let lang = i18n::lang(ctx.into()).await;
    if image.as_ref().is_some_and(|image| !is_image(image)) {
        return reply(ctx, t!(lang, "embed.not_image")).await;
    }
    // A modal has to be the first response to the command.
    let Some(input) =
        poise::execute_modal::<_, _, EmbedModal>(ctx, None, Some(MODAL_TIMEOUT)).await?
    else {
        return Ok(());
    };
    let (mut embed, warning) = build_embed(lang, input);
    let mut message = serenity::CreateMessage::new();
    if let Some(image) = image {
        // Attachment URLs from a command expire, so the image is uploaded again with the message.
        let name = file_name(&image.filename);
        embed = embed.image(format!("attachment://{name}"));
        message = message.add_file(serenity::CreateAttachment::bytes(
            image.download().await?,
            name,
        ));
    }
    let channel_id = channel.map_or(ctx.channel_id(), |channel| channel.id);
    let sent = channel_id.send_message(ctx, message.embed(embed)).await?;

    guild_log::send(
        ctx.into(),
        t!(
            lang,
            "embed.log_sent",
            user = ctx.author().mention(),
            link = sent.link()
        ),
    );
    reply(
        ctx,
        t!(
            lang,
            "embed.sent",
            channel = channel_id.mention(),
            warning = warning
        ),
    )
    .await
}

/// Upraví embed, který dříve poslal bot.
#[poise::command(
    context_menu_command = "Upravit embed",
    category = "admin",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    default_member_permissions = "ADMINISTRATOR"
)]
pub async fn edit_embed(
    ctx: ApplicationContext<'_>,
    mut message: serenity::Message,
) -> Result<(), Error> {
    let lang = i18n::lang(ctx.into()).await;
    if message.author.id != ctx.serenity_context().cache.current_user().id {
        return reply(ctx, t!(lang, "embed.not_ours")).await;
    }
    let Some(old) = message.embeds.first() else {
        return reply(ctx, t!(lang, "embed.no_embed")).await;
    };
    let defaults = EmbedModal {
        title: old.title.clone(),
        text: old.description.clone().unwrap_or_default(),
        color: old.colour.map(|colour| format!("#{}", colour.hex())),
    };
    // The uploaded image stays attached to the message; point the new embed at it again.
    let image = old
        .image
        .as_ref()
        .map(|image| match message.attachments.first() {
            Some(attachment) => format!("attachment://{}", attachment.filename),
            None => image.url.clone(),
        });
    let Some(input) = poise::execute_modal(ctx, Some(defaults), Some(MODAL_TIMEOUT)).await? else {
        return Ok(());
    };
    let (mut embed, warning) = build_embed(lang, input);
    if let Some(image) = image {
        embed = embed.image(image);
    }
    message
        .edit(ctx, serenity::EditMessage::new().embed(embed))
        .await?;

    guild_log::send(
        ctx.into(),
        t!(
            lang,
            "embed.log_edited",
            user = ctx.author().mention(),
            link = message.link()
        ),
    );
    reply(ctx, t!(lang, "embed.edited", warning = warning)).await
}

/// Embed from the modal input, plus a note for the reply when the colour was invalid.
fn build_embed(lang: Lang, input: EmbedModal) -> (serenity::CreateEmbed, String) {
    let mut embed = serenity::CreateEmbed::new().description(input.text);
    if let Some(title) = input.title {
        embed = embed.title(title);
    }
    let mut warning = String::new();
    if let Some(color) = input.color {
        match parse_color(&color) {
            Some(color) => embed = embed.colour(color),
            // Rejecting the whole embed would throw away the typed text.
            None => warning = t!(lang, "embed.bad_color", color = color),
        }
    }
    (embed, warning)
}

/// `#RRGGBB` (the `#` is optional) as `0xRRGGBB`.
fn parse_color(text: &str) -> Option<u32> {
    let text = text.trim();
    let hex = text.strip_prefix('#').unwrap_or(text);
    // `from_str_radix` alone would also accept a sign.
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// File name usable in an `attachment://` URL: only ASCII letters, digits, `.`, `-` and `_`.
fn file_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.trim_matches(['.', '_']).is_empty() {
        "image".to_owned()
    } else {
        name
    }
}

async fn reply(ctx: ApplicationContext<'_>, content: String) -> Result<(), Error> {
    ctx.send(CreateReply::default().content(content).ephemeral(true))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color("#474851"), Some(0x474851));
        assert_eq!(parse_color(" 5865f2 "), Some(0x5865F2));
        assert_eq!(parse_color("#12"), None);
        assert_eq!(parse_color("#gggggg"), None);
        assert_eq!(parse_color("#+12345"), None);
    }

    #[test]
    fn file_names() {
        assert_eq!(file_name("pravidla.gif"), "pravidla.gif");
        assert_eq!(file_name("můj obrázek.png"), "m_j_obr_zek.png");
        assert_eq!(file_name("..."), "image");
    }
}
