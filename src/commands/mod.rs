//! Slash commands, grouped by feature area.

mod core;

use crate::bot::{Data, Error};

/// Every command the bot registers.
pub fn all() -> Vec<poise::Command<Data, Error>> {
    vec![core::ping(), core::status()]
}
