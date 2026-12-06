//! Prompt text from the channel history, and splitting answers into Discord messages.

use crate::i18n::{Lang, t};

/// One earlier message of the channel.
#[derive(Debug)]
pub struct Line {
    pub author: String,
    pub text: String,
}

/// The history (oldest first) and the new message as one text prompt. Plain text instead of
/// chat roles works the same with every provider (Anthropic would need alternating roles).
/// The wording follows the guild's language, so the model tends to answer in it.
pub fn build(lang: Lang, history: &[Line], author: &str, input: &str) -> String {
    if history.is_empty() {
        return t!(lang, "ai.prompt_single", author = author, input = input);
    }
    let chat = history
        .iter()
        .map(|line| format!("{}: {}", line.author, line.text))
        .collect::<Vec<_>>()
        .join("\n");
    t!(
        lang,
        "ai.prompt_history",
        chat = chat,
        author = author,
        input = input
    )
}

/// Splits `text` into parts of at most `max` characters, cutting at a line break or a space
/// when there is one, so words are not torn apart.
pub fn split(text: &str, max: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let Some((limit, _)) = rest.char_indices().nth(max) else {
            parts.push(rest.to_owned());
            break;
        };
        let head = &rest[..limit];
        let cut = head
            .rfind('\n')
            .or_else(|| head.rfind(' '))
            .filter(|&at| at > 0)
            .unwrap_or(limit);
        parts.push(rest[..cut].trim_end().to_owned());
        rest = rest[cut..].trim_start();
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_with_and_without_history() {
        assert_eq!(
            build(Lang::Cs, &[], "Pepa", "ahoj"),
            "Uživatel Pepa říká: ahoj"
        );
        assert_eq!(build(Lang::En, &[], "Pepa", "hi"), "User Pepa says: hi");
        let history = [
            Line {
                author: "Jana".into(),
                text: "čau".into(),
            },
            Line {
                author: "bot".into(),
                text: "nazdar".into(),
            },
        ];
        let prompt = build(Lang::Cs, &history, "Pepa", "ahoj");
        assert!(prompt.starts_with("[Historie chatu pro kontext]\nJana: čau\nbot: nazdar\n\n"));
        assert!(prompt.contains("[Nová zpráva]\nPepa: ahoj\n"));
    }

    #[test]
    fn split_prefers_line_breaks_and_spaces() {
        assert_eq!(split("  krátké  ", 10), ["krátké"]);
        assert_eq!(split("", 10), Vec::<String>::new());
        assert_eq!(split("první řádek\ndruhý", 15), ["první řádek", "druhý"]);
        assert_eq!(split("aaa bbb ccc", 8), ["aaa bbb", "ccc"]);
        assert_eq!(split("ěščřžýáíé", 4), ["ěščř", "žýáí", "é"]);
        for part in split(&"slovo ".repeat(1000), 2000) {
            assert!(part.chars().count() <= 2000);
        }
    }
}
