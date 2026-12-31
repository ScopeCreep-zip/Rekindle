//! What the word being written can be completed to: `@` a member, `#` a
//! channel, `:` an emoji. Only what will mean something once it is sent is
//! offered, so a member whose name cannot be written as one word is not.

use rekindle_types::draft::Draft;
use rekindle_types::subscription_events::ConversationRef;

use super::editor::caret;
use super::list::{Item, Row};
use crate::store::Store;
use crate::text::Safe;

/// The most that is offered at once. More is a list to read, not a word to
/// finish.
const MOST_OFFERS: usize = 8;

/// The letters after `:` before emoji are offered: a lone colon ends a
/// clause far more often than it begins a name.
const EMOJI_FROM: usize = 2;

/// What kind of name is being written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Member,
    Channel,
    Emoji,
}

/// The word the caret is at the end of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    /// Where its sign stands, in bytes.
    pub start: usize,
    /// What follows the sign.
    pub word: String,
}

/// One way to finish the word.
#[derive(Debug, Clone)]
pub struct Offer {
    /// What takes the place of the whole word, its sign included.
    pub text: String,
    pub row: Row,
}

/// Whether the Host reads `character` as part of a name after `@`.
fn in_name(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-')
}

/// The word being written, when it begins with a sign that can be completed.
#[must_use]
pub fn token(draft: &Draft) -> Option<Token> {
    let before = draft.text.get(..caret(draft))?;
    let word_from = before
        .char_indices()
        .rev()
        .take_while(|(_, character)| in_name(*character) || *character == '+')
        .last()
        .map_or(before.len(), |(at, _)| at);
    let (head, word) = before.split_at(word_from);
    let (start, sign) = head.char_indices().next_back()?;
    let kind = match sign {
        '@' => Kind::Member,
        '#' => Kind::Channel,
        ':' => Kind::Emoji,
        _ => return None,
    };
    // `name@host`, `10:30` and `C#` are words of their own.
    let (lead, _) = head.split_at(start);
    let begins = lead
        .chars()
        .next_back()
        .is_none_or(|character| character.is_whitespace() || character == '(');
    let enough = kind != Kind::Emoji || word.chars().count() >= EMOJI_FROM;
    (begins && enough).then(|| Token {
        kind,
        start,
        word: word.to_owned(),
    })
}

/// How well `name` answers `word`: it begins with it, it holds it, or not at
/// all.
fn rank(name: &str, word: &str) -> Option<u8> {
    if name.starts_with(word) {
        Some(0)
    } else {
        name.contains(word).then_some(1)
    }
}

/// What `token` can be completed to in `of`, the best first.
#[must_use]
pub fn offers(token: &Token, of: &ConversationRef, store: &Store) -> Vec<Offer> {
    let word = token.word.to_lowercase();
    let community = of.community().and_then(|key| store.community(key));
    // The name it is matched and sorted by, what is written, and what is
    // said beside it.
    let mut found: Vec<(u8, String, String, String, String)> = Vec::new();
    match token.kind {
        Kind::Member => {
            for member in community.iter().flat_map(|held| &held.members) {
                let name = member.display_name.as_str();
                if name.is_empty() || !name.chars().all(in_name) {
                    continue;
                }
                let sorted = name.to_lowercase();
                if let Some(rank) = rank(&sorted, &word) {
                    let role = Safe::line(&member.display_role).as_str().to_owned();
                    found.push((rank, sorted, format!("@{name}"), format!("@{name}"), role));
                }
            }
        }
        Kind::Channel => {
            for channel in community.iter().flat_map(|held| &held.view.channels) {
                let name = Safe::line(&channel.name);
                let sorted = name.as_str().to_lowercase();
                if let Some(rank) = rank(&sorted, &word) {
                    let written = format!("#{}", name.as_str());
                    let topic = Safe::line(&channel.topic).as_str().to_owned();
                    found.push((rank, sorted, written.clone(), written, topic));
                }
            }
        }
        Kind::Emoji => {
            for emoji in emojis::iter() {
                let best = emoji
                    .shortcodes()
                    .filter_map(|code| Some((rank(code, &word)?, code)))
                    .min();
                if let Some((rank, code)) = best {
                    let shown = format!("{} {code}", emoji.as_str());
                    let written = emoji.as_str().to_owned();
                    found.push((rank, code.to_owned(), written, shown, String::new()));
                }
            }
        }
    }
    found.sort_by(|a, b| (a.0, a.1.len(), &a.1).cmp(&(b.0, b.1.len(), &b.1)));
    found
        .into_iter()
        .take(MOST_OFFERS)
        .enumerate()
        .map(|(at, (_, _, text, shown, right))| Offer {
            text: format!("{text} "),
            row: Row {
                right,
                ..Row::new(Item::Entry(at), shown)
            },
        })
        .collect()
}

/// The emoji `text` names, as `:tada:` or `tada`; `None` when it names none
/// and is to be taken as it is.
#[must_use]
pub fn emoji(text: &str) -> Option<&'static str> {
    let code = text.trim().trim_matches(':');
    emojis::get_by_shortcode(code).map(emojis::Emoji::as_str)
}

#[cfg(test)]
#[path = "completion_tests.rs"]
mod tests;
