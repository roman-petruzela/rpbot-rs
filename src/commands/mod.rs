//! Slash commands, grouped by feature area.

mod admin;
mod core;
mod embed;

use crate::bot::{Data, Error};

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
        embed::embed(),
        embed::edit_embed(),
    ]
}
