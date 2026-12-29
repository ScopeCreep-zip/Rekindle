//! What asks for the user: unread messages counted by rank, and added up from
//! a conversation to its tab and its session.

use std::iter::Sum;
use std::num::NonZeroU32;
use std::ops::Add;

use serde::{Deserialize, Serialize};

/// Why unread messages matter, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rank {
    /// Ordinary messages in a channel or thread.
    Message,
    /// A direct or group message.
    Direct,
    /// We were mentioned.
    Mention,
}

/// Unread messages, each counted once, under its own rank. Every count is
/// kept, so reading the mentions leaves the ordinary messages unread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Unread {
    pub messages: u32,
    pub direct: u32,
    pub mentions: u32,
}

/// The highest rank unread and how many of it there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Badge {
    pub rank: Rank,
    pub count: NonZeroU32,
}

impl Unread {
    /// The badge to show; `None` when everything is read.
    #[must_use]
    pub fn badge(self) -> Option<Badge> {
        [
            (Rank::Mention, self.mentions),
            (Rank::Direct, self.direct),
            (Rank::Message, self.messages),
        ]
        .into_iter()
        .find_map(|(rank, count)| {
            Some(Badge {
                rank,
                count: NonZeroU32::new(count)?,
            })
        })
    }
}

impl Add for Unread {
    type Output = Self;

    /// Counts stop at the largest number rather than starting over.
    fn add(self, other: Self) -> Self {
        Self {
            messages: self.messages.saturating_add(other.messages),
            direct: self.direct.saturating_add(other.direct),
            mentions: self.mentions.saturating_add(other.mentions),
        }
    }
}

impl Sum for Unread {
    fn sum<I: Iterator<Item = Self>>(counts: I) -> Self {
        counts.fold(Self::default(), Add::add)
    }
}

#[cfg(test)]
#[path = "attention_tests.rs"]
mod tests;
