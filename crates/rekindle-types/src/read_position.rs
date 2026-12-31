//! What this identity has read of one conversation, of any kind.
//!
//! It is the set of messages seen, each named by its place in its author's
//! stream. "Read up to here" cannot be right, neither for the conversation nor
//! for one author:
//!
//! - a message that arrives late stands above ones already read, and nobody
//!   saw it;
//! - an author's devices number their messages each in an epoch of its own, at
//!   the same time, so the later epoch does not come after the earlier one;
//! - a missing number may be an edit or a reaction, so a hole in the messages
//!   does not say that one is missing.
//!
//! What was seen is known exactly, so that is what is kept. It stays small:
//! numbers seen in order are one run ([`SeqSet`]).

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::epoch::{Epoch, StreamPlace};
use crate::seq_set::{NotARun, SeqSet};

/// A message as a reader names it. An id is its author's own, so two authors
/// can use the same one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRef {
    pub author: String,
    pub message_id: String,
}

/// What a reader saw of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Seen {
    /// These messages, which were shown, and no other: one that was jumped
    /// over stays unread.
    Messages(Vec<MessageRef>),
    /// All that is held now, because the user asked for it.
    Everything,
}

/// The read position in one conversation.
///
/// Two of an identity's devices join their positions with
/// [`join`](Self::join). It gives the same answer in any order and however
/// often it is repeated.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadPosition {
    /// The epoch of this position, `None` until it was first marked unread.
    /// Marking the conversation unread begins a new one, which replaces any
    /// older one whole, so it is not undone by what another device had already
    /// read.
    epoch: Option<Epoch>,
    /// The numbers seen, by author and by the epoch of the author's stream.
    seen: BTreeMap<String, BTreeMap<Epoch, SeqSet>>,
}

/// Consecutive messages of one author, all seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeenRun<'a> {
    pub author: &'a str,
    pub epoch: Epoch,
    pub first: u64,
    pub last: u64,
}

impl ReadPosition {
    /// The epoch of this position.
    #[must_use]
    pub const fn epoch(&self) -> Option<Epoch> {
        self.epoch
    }

    /// Whether the message at `place` in `author`'s stream has been read.
    #[must_use]
    pub fn covers(&self, author: &str, place: StreamPlace) -> bool {
        self.seen
            .get(author)
            .and_then(|epochs| epochs.get(&place.epoch))
            .is_some_and(|seen| seen.contains(place.seq))
    }

    /// Everything seen, by author, epoch and number.
    pub fn runs(&self) -> impl Iterator<Item = SeenRun<'_>> {
        self.seen.iter().flat_map(|(author, epochs)| {
            epochs.iter().flat_map(move |(epoch, seen)| {
                seen.runs().map(move |(first, last)| SeenRun {
                    author,
                    epoch: *epoch,
                    first,
                    last,
                })
            })
        })
    }

    /// The position stored as `epoch` and its runs.
    ///
    /// # Errors
    /// One of them is not a run.
    pub fn restored<'a>(
        epoch: Option<Epoch>,
        runs: impl IntoIterator<Item = SeenRun<'a>>,
    ) -> Result<Self, NotARun> {
        let mut position = Self {
            epoch,
            seen: BTreeMap::new(),
        };
        for run in runs {
            position
                .of(run.author, run.epoch)
                .insert(run.first, run.last)?;
        }
        Ok(position)
    }

    /// The user saw the message at each of these places. Returns whether any
    /// was unread.
    ///
    /// # Errors
    /// A place is not in a stream, whose numbers begin at 1.
    pub fn read<'a>(
        &mut self,
        seen: impl IntoIterator<Item = (&'a str, StreamPlace)>,
    ) -> Result<bool, NotARun> {
        let mut moved = false;
        for (author, place) in seen {
            moved |= self.of(author, place.epoch).insert(place.seq, place.seq)?;
        }
        Ok(moved)
    }

    /// Mark the messages at these places unread, in the epoch `begun` by the
    /// time authority. What else was read stays read.
    pub fn mark_unread<'a>(
        &mut self,
        begun: Epoch,
        unread: impl IntoIterator<Item = (&'a str, StreamPlace)>,
    ) {
        for (author, place) in unread {
            let Some(epochs) = self.seen.get_mut(author) else {
                continue;
            };
            if let Some(seen) = epochs.get_mut(&place.epoch) {
                seen.remove(place.seq);
            }
            epochs.retain(|_, seen| !seen.is_empty());
        }
        // Nothing empty is kept, so that equal positions compare equal.
        self.seen.retain(|_, epochs| !epochs.is_empty());
        self.epoch = Some(begun);
    }

    /// Take in the position another of our devices holds. Returns whether
    /// ours changed.
    pub fn join(&mut self, other: &Self) -> bool {
        match other.epoch.cmp(&self.epoch) {
            Ordering::Less => false,
            Ordering::Equal => {
                let mut moved = false;
                for (author, epochs) in &other.seen {
                    for (epoch, seen) in epochs {
                        moved |= self.of(author, *epoch).union(seen);
                    }
                }
                moved
            }
            Ordering::Greater => {
                self.clone_from(other);
                true
            }
        }
    }

    /// The numbers seen of `author` in `epoch`, to add to.
    fn of(&mut self, author: &str, epoch: Epoch) -> &mut SeqSet {
        self.seen
            .entry(author.to_owned())
            .or_default()
            .entry(epoch)
            .or_default()
    }
}

#[cfg(test)]
#[path = "read_position_tests.rs"]
mod tests;
