//! Translations: the bot's replies and log messages follow the language chosen per guild.
//!
//! Texts live in `locales/<code>.toml` (embedded in the binary) under dotted keys such as
//! `voice.locked`, with `{placeholders}` filled by [`t!`]. A key missing in a language falls
//! back to Czech, the language the bot was written in.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

use poise::serenity_prelude::{Cache, GuildId};
use sqlx::SqlitePool;

use crate::bot::{Context, Data, Error};
use crate::db::settings;

/// A language the bot can speak.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, poise::ChoiceParameter)]
pub enum Lang {
    #[default]
    #[name = "Čeština"]
    Cs,
    #[name = "English"]
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Cs, Lang::En];

    /// Code stored in the database.
    pub fn code(self) -> &'static str {
        match self {
            Self::Cs => "cs",
            Self::En => "en",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|lang| lang.code() == code)
    }

    /// Czech for Czech Discord locales ("cs"), English for everything else.
    pub fn from_locale(locale: &str) -> Self {
        if locale.starts_with("cs") {
            Self::Cs
        } else {
            Self::En
        }
    }

    fn catalog(self) -> &'static HashMap<String, String> {
        static CS: OnceLock<HashMap<String, String>> = OnceLock::new();
        static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
        match self {
            Self::Cs => CS.get_or_init(|| load(include_str!("../locales/cs.toml"))),
            Self::En => EN.get_or_init(|| load(include_str!("../locales/en.toml"))),
        }
    }
}

/// The language chosen with `/language`, if the guild has chosen one.
pub async fn stored_lang(pool: &SqlitePool, guild_id: GuildId) -> Option<Lang> {
    match settings::language(pool, guild_id.get() as i64).await {
        Ok(code) => code.as_deref().and_then(Lang::from_code),
        Err(err) => {
            // A reply should not fail because of this, the locale decides instead.
            tracing::warn!(%guild_id, "cannot read the guild language: {err}");
            None
        }
    }
}

/// The guild's language: the one chosen with `/language`, otherwise by the guild's locale.
pub async fn guild_lang(pool: &SqlitePool, cache: &Cache, guild_id: GuildId) -> Lang {
    if let Some(lang) = stored_lang(pool, guild_id).await {
        return lang;
    }
    cache.guild(guild_id).map_or_else(Lang::default, |guild| {
        Lang::from_locale(&guild.preferred_locale)
    })
}

/// Language of the command's guild; in DMs the user's Discord locale.
pub async fn lang(ctx: Context<'_>) -> Lang {
    match ctx.guild_id() {
        Some(guild_id) => guild_lang(&ctx.data().pool, ctx.cache(), guild_id).await,
        None => ctx.locale().map_or_else(Lang::default, Lang::from_locale),
    }
}

/// Text for `key` in `lang` with `{name}` placeholders replaced by `args`.
/// A key that exists in no language is returned as it is (and logged), never an empty reply.
pub fn translate(lang: Lang, key: &str, args: &[(&str, &str)]) -> String {
    let text = lang
        .catalog()
        .get(key)
        .or_else(|| Lang::Cs.catalog().get(key));
    let Some(text) = text else {
        tracing::error!(key, "missing translation");
        return key.to_owned();
    };
    fill(text, args)
}

/// Single pass, so a value that contains `{other}` is never substituted again.
fn fill(text: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => match args.iter().find(|(name, _)| *name == &after[..end]) {
                Some((_, value)) => {
                    out.push_str(value);
                    rest = &after[end + 1..];
                }
                None => {
                    out.push('{');
                    rest = after;
                }
            },
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parses a locale file into `dotted.key -> text`.
fn load(source: &str) -> HashMap<String, String> {
    let mut messages = HashMap::new();
    match source.parse::<toml::Table>() {
        Ok(table) => flatten("", &table, &mut messages),
        Err(err) => tracing::error!("invalid locale file: {err}"),
    }
    messages
}

fn flatten(prefix: &str, table: &toml::Table, out: &mut HashMap<String, String>) {
    for (name, value) in table {
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        match value {
            toml::Value::String(text) => {
                out.insert(key, text.clone());
            }
            toml::Value::Table(table) => flatten(&key, table, out),
            _ => tracing::error!(key, "locale value is not a string"),
        }
    }
}

/// Discord locales that get the English texts of `locales/commands.en.toml`.
const ENGLISH_LOCALES: [&str; 2] = ["en-US", "en-GB"];

fn command_texts() -> &'static HashMap<String, String> {
    static TEXTS: OnceLock<HashMap<String, String>> = OnceLock::new();
    TEXTS.get_or_init(|| load(include_str!("../locales/commands.en.toml")))
}

/// Key prefix of a command in `commands.en.toml`: `/aiconfig channel add` is
/// `cmd.aiconfig_channel_add` (`parents` is `aiconfig_channel_`; poise only knows the full
/// name after the framework starts).
fn command_key(parents: &str, command: &poise::Command<Data, Error>) -> String {
    format!("cmd.{parents}{}", command.name)
}

type Localizations = Cow<'static, [(Cow<'static, str>, Cow<'static, str>)]>;

/// Adds the English names and descriptions of commands and their parameters, which Discord shows
/// to users whose client is in English. The base texts stay Czech. Missing entries are skipped.
pub fn localize_commands(commands: &mut [poise::Command<Data, Error>]) {
    localize_in("", commands);
}

fn localize_in(parents: &str, commands: &mut [poise::Command<Data, Error>]) {
    let texts = command_texts();
    let add = |map: &mut Localizations, key: String| {
        if let Some(text) = texts.get(&key) {
            for locale in ENGLISH_LOCALES {
                map.to_mut().push((locale.into(), text.clone().into()));
            }
        }
    };
    for command in commands {
        let key = command_key(parents, command);
        add(&mut command.name_localizations, format!("{key}.name"));
        add(
            &mut command.description_localizations,
            format!("{key}.description"),
        );
        for parameter in &mut command.parameters {
            let key = format!("{key}.params.{}", parameter.name);
            add(&mut parameter.name_localizations, format!("{key}.name"));
            add(
                &mut parameter.description_localizations,
                format!("{key}.description"),
            );
        }
        localize_in(
            &format!("{parents}{}_", command.name),
            &mut command.subcommands,
        );
    }
}

/// `t!(lang, "voice.locked", user = member)`: the translated text with `{name}` filled in.
/// Values are anything with `to_string()`; the key must be a literal so tests can check it.
macro_rules! t {
    ($lang:expr, $key:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::translate(
            $lang,
            $key,
            &[$((stringify!($name), $value.to_string().as_str())),*],
        )
    };
}
pub(crate) use t;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn fills_placeholders_once() {
        assert_eq!(
            fill("a {x} b {y}", &[("x", "{y}"), ("y", "2")]),
            "a {y} b 2"
        );
        assert_eq!(fill("{unknown} {x", &[("x", "1")]), "{unknown} {x");
        assert_eq!(fill("bez", &[]), "bez");
    }

    #[test]
    fn locale_codes() {
        assert_eq!(Lang::from_locale("cs"), Lang::Cs);
        assert_eq!(Lang::from_locale("en-US"), Lang::En);
        assert_eq!(Lang::from_locale("de"), Lang::En);
        assert_eq!(Lang::from_code("en"), Some(Lang::En));
        assert_eq!(Lang::from_code("xx"), None);
    }

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}').map(|(name, _)| name))
            .collect()
    }

    #[test]
    fn languages_have_the_same_keys_and_placeholders() {
        let cs = Lang::Cs.catalog();
        let en = Lang::En.catalog();
        assert!(!cs.is_empty() && !en.is_empty());
        for (key, text) in cs {
            let other = en
                .get(key)
                .unwrap_or_else(|| panic!("`{key}` is not in en"));
            assert_eq!(
                placeholders(text),
                placeholders(other),
                "placeholders of `{key}`"
            );
        }
        for key in en.keys() {
            assert!(cs.contains_key(key), "`{key}` is not in cs");
        }
    }

    /// Every `t!(lang, "key", ...)` in the sources must name an existing key.
    #[test]
    fn used_keys_exist() {
        fn walk(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, files);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    files.push(path);
                }
            }
        }
        let mut files = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let cs = Lang::Cs.catalog();
        let mut used = 0;
        for file in files {
            // Examples in this file's own comments.
            if file.ends_with("i18n.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&file).unwrap();
            for (at, _) in source.match_indices("t!(") {
                // Not `assert!(` and the like: `t!` must start a word.
                if source[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let call = &source[at + 3..];
                // `t!(lang, "key"`; skips macro definitions such as `t!($lang:expr, …`.
                let Some((_, rest)) = call.split_once(',') else {
                    continue;
                };
                let Some(rest) = rest.trim_start().strip_prefix('"') else {
                    continue;
                };
                let Some((key, _)) = rest.split_once('"') else {
                    continue;
                };
                if key.contains(|c: char| {
                    !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_')
                }) {
                    continue;
                }
                assert!(
                    cs.contains_key(key),
                    "{}: unknown key `{key}`",
                    file.display()
                );
                used += 1;
            }
        }
        assert!(used > 0);
    }

    /// Every command and parameter has an English text for Discord, so none is forgotten.
    #[test]
    fn commands_are_localized() {
        fn check(
            parents: &str,
            commands: &[poise::Command<Data, Error>],
            missing: &mut Vec<String>,
        ) {
            let texts = command_texts();
            for command in commands {
                let key = command_key(parents, command);
                if command.description.is_some()
                    && !texts.contains_key(&format!("{key}.description"))
                {
                    missing.push(format!("{key}.description"));
                }
                // Context menu commands have no visible parameters.
                let parameters = if command.context_menu_name.is_some() {
                    &[][..]
                } else {
                    &command.parameters[..]
                };
                for parameter in parameters {
                    let key = format!("{key}.params.{}", parameter.name);
                    for part in ["name", "description"] {
                        if !texts.contains_key(&format!("{key}.{part}")) {
                            missing.push(format!("{key}.{part}"));
                        }
                    }
                }
                check(
                    &format!("{parents}{}_", command.name),
                    &command.subcommands,
                    missing,
                );
            }
        }
        let mut missing = Vec::new();
        check("", &crate::commands::all(), &mut missing);
        assert!(missing.is_empty(), "missing: {missing:#?}");
    }
}
