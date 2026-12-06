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
        admin::admin(),
        embed::edit_embed(),
        fun::pero(),
        fun::mince(),
        fun::random(),
        fun::eight_ball(),
        fun::quote(),
        fun::jumpscare(),
        ai::ai(),
        music::play(),
        music::queue(),
        music::nowplaying(),
        music::pause(),
        music::resume(),
        music::skip(),
        music::stop(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use poise::serenity_prelude::Permissions;

    type Command = poise::Command<Data, Error>;

    fn find<'a>(commands: &'a [Command], path: &[&str]) -> &'a Command {
        let (name, rest) = path.split_first().expect("empty path");
        let command = commands
            .iter()
            .find(|command| command.name == *name)
            .unwrap_or_else(|| panic!("no command `{name}`"));
        if rest.is_empty() {
            command
        } else {
            find(&command.subcommands, rest)
        }
    }

    /// Discord allows command, group and subcommand: three names.
    fn depth(command: &Command) -> usize {
        1 + command.subcommands.iter().map(depth).max().unwrap_or(0)
    }

    #[test]
    fn discord_nesting_limit() {
        for command in all() {
            assert!(
                depth(&command) <= 3,
                "`/{}` is nested too deep",
                command.name
            );
        }
    }

    /// Admin settings are only reachable through `/admin`, whose permissions cover them all.
    #[test]
    fn admin_tree_is_protected_once() {
        let commands = all();
        let admin = find(&commands, &["admin"]);
        assert!(admin.guild_only);
        assert_eq!(admin.required_permissions, Permissions::ADMINISTRATOR);
        assert_eq!(admin.default_member_permissions, Permissions::ADMINISTRATOR);
        for name in ["admin", "edit_embed"] {
            assert_eq!(
                find(&commands, &[name]).default_member_permissions,
                Permissions::ADMINISTRATOR,
                "`{name}`"
            );
        }
        for command in &commands {
            if !["admin", "edit_embed"].contains(&command.name.as_ref()) {
                assert!(
                    command.default_member_permissions.is_empty(),
                    "`/{}` looks admin-only but is outside `/admin`",
                    command.name
                );
            }
        }
        // Only shutting the whole bot down stays with the bot owner.
        assert!(find(&commands, &["admin", "bot", "shutdown"]).owners_only);
        assert!(!find(&commands, &["admin", "bot", "restart"]).owners_only);
    }
}
