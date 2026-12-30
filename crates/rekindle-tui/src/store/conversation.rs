//! What this client holds of one conversation. Every pane that shows it
//! draws from here, so they cannot disagree.
//!
//! Rows are kept by their place, so it does not matter in which order pages
//! and events bring them: one that arrives twice is one row.

use std::collections::BTreeMap;

use rekindle_types::attention::Unread;
use rekindle_types::dto::channel_message::ReactionGroup;
use rekindle_types::epoch::Epoch;
use rekindle_types::history_place::{HistoryCursor, HistoryPage, HistoryPlace};
use rekindle_types::message::{DeliveryRetry, SendState};

use super::message::{Body, Message};
use super::waiting::{About, Waiting};
use crate::text::Safe;

/// How many rows a page asks for.
pub const PAGE: u32 = 50;

/// How far the history is loaded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Loaded {
    /// Nothing was asked for, or what was shown is out of date.
    #[default]
    Nothing,
    /// The newest page is on its way.
    Newest,
    /// There is an older page to ask for.
    More,
    /// It is on its way.
    Older,
    /// The first message is here.
    All,
    /// The last page asked for did not come, for this reason.
    Failed(Safe),
}

/// Something that changes one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageChange {
    /// Its author changed it; no text while its key is missing.
    Edited(Option<Safe>),
    /// Its author deleted it.
    Deleted,
    RemovedBy(String),
    Sent {
        state: SendState,
        failure: Option<Safe>,
        retry: Option<DeliveryRetry>,
    },
    Reacted {
        emoji: String,
        who: String,
        added: bool,
    },
    Pinned(bool),
    FileSaved,
}

#[derive(Debug, Clone, Default)]
pub struct Conversation {
    rows: BTreeMap<HistoryPlace, Message>,
    /// The epoch of the pages held.
    epoch: Option<Epoch>,
    loaded: Loaded,
    unread: Unread,
    /// Who is typing: their key, and what to call them.
    typing: BTreeMap<String, Safe>,
    /// Changes to messages that are not held yet.
    waiting: Waiting,
}

impl Conversation {
    /// The rows, oldest first.
    pub fn rows(&self) -> impl DoubleEndedIterator<Item = &Message> {
        self.rows.values()
    }

    #[must_use]
    pub fn row(&self, place: &HistoryPlace) -> Option<&Message> {
        self.rows.get(place)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[must_use]
    pub const fn loaded(&self) -> &Loaded {
        &self.loaded
    }

    /// Where the message `id` stands. A reply names its message by id alone,
    /// and an id is its author's own, so the newest one is meant.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Message> {
        self.rows
            .values()
            .rev()
            .find(|row| row.id.as_deref() == Some(id))
    }

    #[must_use]
    pub const fn unread(&self) -> Unread {
        self.unread
    }

    pub fn set_unread(&mut self, unread: Unread) {
        self.unread = unread;
    }

    /// The first row not read yet, when it is among the ones held: the count
    /// is the Host's, and our own messages are never in it.
    #[must_use]
    pub fn first_unread(&self) -> Option<&HistoryPlace> {
        let unread = self.unread.messages + self.unread.direct + self.unread.mentions;
        let nth = usize::try_from(unread.checked_sub(1)?).ok()?;
        self.rows
            .iter()
            .rev()
            .filter(|(_, row)| row.is_message() && !row.own)
            .nth(nth)
            .map(|(place, _)| place)
    }

    /// Who is typing, by the names the Host gave them.
    pub fn typing(&self) -> impl Iterator<Item = &Safe> {
        self.typing.values()
    }

    pub fn set_typing(&mut self, who: String, name: Option<&str>) {
        match name {
            Some(name) => {
                self.typing.insert(who, Safe::line(name));
            }
            None => {
                self.typing.remove(&who);
            }
        }
    }

    /// Whether the newest page has to be asked for. It counts as asked for
    /// from here on.
    pub fn ask_newest(&mut self) -> bool {
        let ask = self.loaded == Loaded::Nothing;
        if ask {
            self.loaded = Loaded::Newest;
        }
        ask
    }

    /// The cursor of the page before the ones held, when there is one and it
    /// is not on its way already.
    pub fn ask_older(&mut self) -> Option<HistoryCursor> {
        if !matches!(self.loaded, Loaded::More | Loaded::Failed(_)) {
            return None;
        }
        let cursor = HistoryCursor {
            epoch: self.epoch?,
            place: self.rows.keys().next()?.clone(),
        };
        self.loaded = Loaded::Older;
        Some(cursor)
    }

    /// Take a page. Returns whether the newest one has to be asked for again,
    /// because the Host no longer holds the history these pages were from.
    pub fn take<T: Into<Message>>(&mut self, page: HistoryPage<T>) -> bool {
        match page {
            HistoryPage::Messages { epoch, messages } => {
                self.epoch = Some(epoch);
                self.loaded = if messages.len() < PAGE as usize {
                    Loaded::All
                } else {
                    Loaded::More
                };
                for message in messages {
                    // A page is the Host's history with every change in it.
                    let message = message.into();
                    self.waiting.forget(&message);
                    self.put(message);
                }
                false
            }
            HistoryPage::Reset => {
                self.rows.clear();
                self.waiting.clear();
                self.epoch = None;
                self.loaded = Loaded::Newest;
                true
            }
        }
    }

    pub fn failed(&mut self, why: &str) {
        self.loaded = Loaded::Failed(Safe::line(why));
    }

    /// What is held may have missed something: the newest page is asked for
    /// again, over the rows that stay on screen until it comes.
    pub fn outdated(&mut self) {
        self.loaded = Loaded::Nothing;
        self.typing.clear();
    }

    /// Put a row in its place, and apply what waited for it. Before the
    /// first page there is nothing to put it into: the page will hold it.
    pub fn put_live(&mut self, message: Message) {
        self.typing.remove(&message.author);
        if self.epoch.is_none() {
            return;
        }
        let early = self.waiting.take(&message);
        let (id, author) = (message.id.clone(), message.author.clone());
        self.put(message);
        if let Some(id) = id {
            for change in early {
                self.change(&id, Some(&author), change);
            }
        }
    }

    /// How many changes wait for a message not held, and how many gave way
    /// at the limit.
    #[must_use]
    pub fn early(&self) -> (usize, u64) {
        (self.waiting.len(), self.waiting.dropped())
    }

    fn put(&mut self, message: Message) {
        self.rows.insert(message.place.clone(), message);
    }

    /// Change the message `id`, of `author` when the change names one. A
    /// change to a message not held waits for it, once the history is.
    pub fn change(&mut self, id: &str, author: Option<&str>, change: MessageChange) {
        let named = |row: &Message| {
            row.id.as_deref() == Some(id) && author.is_none_or(|author| row.author == author)
        };
        if !self.rows.values().any(named) {
            if self.epoch.is_some() {
                let about = About::Named {
                    id: id.to_owned(),
                    author: author.map(str::to_owned),
                };
                self.waiting.hold(about, change);
            }
            return;
        }
        if change == MessageChange::Deleted {
            self.rows.retain(|_, row| !named(row));
            return;
        }
        let Some(row) = self.rows.values_mut().rev().find(|row| named(row)) else {
            return;
        };
        match change {
            MessageChange::Edited(text) => {
                // A removed message stays removed.
                if !matches!(row.body, Body::RemovedBy(_)) {
                    row.edited = true;
                    row.body = match (text, &row.body) {
                        (None, _) => Body::AwaitsKey,
                        (Some(text), Body::Hidden(_)) => Body::Hidden(text),
                        (Some(text), _) => Body::Text(text),
                    };
                }
            }
            MessageChange::Deleted => {}
            MessageChange::RemovedBy(moderator) => {
                row.body = Body::RemovedBy(moderator);
                row.edited = false;
                row.reactions.clear();
                (row.poll, row.file) = (None, None);
            }
            MessageChange::Sent {
                state,
                failure,
                retry,
            } => {
                row.state = state;
                row.failure = failure;
                row.retry = retry;
            }
            MessageChange::Reacted { emoji, who, added } => {
                react(&mut row.reactions, emoji, who, added);
            }
            MessageChange::Pinned(pinned) => row.pinned = pinned,
            MessageChange::FileSaved => {
                if let Some(file) = &mut row.file {
                    file.downloaded = true;
                }
            }
        }
    }

    /// Change our own message, which the outbox calls `id`.
    pub fn change_own(&mut self, id: &str, change: MessageChange) {
        let named = self
            .rows
            .values()
            .rev()
            .find(|row| row.own && row.outbox_id() == Some(id));
        match named.map(|row| (row.id.clone(), row.author.clone())) {
            Some((Some(held), author)) => self.change(&held, Some(&author), change),
            None if self.epoch.is_some() => self.waiting.hold(About::Own(id.to_owned()), change),
            // A line that is no message has no state, and before the first
            // page there is nothing to wait in.
            Some((None, _)) | None => {}
        }
    }

    /// The file `attachment` of some message here was saved.
    pub fn file_saved(&mut self, attachment: &str) {
        let holder = self.rows.values().find_map(|row| {
            (row.file.as_ref()?.attachment_id == attachment).then(|| row.id.clone())?
        });
        if let Some(id) = holder {
            self.change(&id, None, MessageChange::FileSaved);
        }
    }

    /// `author`'s gap was filled: its lines go.
    pub fn close_gaps(&mut self, author: &str) {
        self.rows
            .retain(|_, row| row.body != Body::Gap || row.author != author);
    }

    /// These messages disappeared.
    pub fn expire(&mut self, ids: &[String]) {
        self.rows
            .retain(|_, row| !row.id.as_ref().is_some_and(|id| ids.contains(id)));
    }
}

/// Add `who` to the group of `emoji`, or take them out of it. Doing either
/// twice changes nothing.
fn react(groups: &mut Vec<ReactionGroup>, emoji: String, who: String, added: bool) {
    let at = groups.iter().position(|group| group.emoji == emoji);
    if added {
        let at = at.unwrap_or_else(|| {
            groups.push(ReactionGroup {
                emoji,
                count: 0,
                reactors: Vec::new(),
            });
            groups.len() - 1
        });
        let group = &mut groups[at];
        if !group.reactors.contains(&who) {
            group.reactors.push(who);
            group.count += 1;
        }
    } else if let Some(at) = at {
        let group = &mut groups[at];
        let before = group.reactors.len();
        group.reactors.retain(|reactor| *reactor != who);
        if group.reactors.len() < before {
            group.count = group.count.saturating_sub(1);
        }
        if group.count == 0 {
            groups.remove(at);
        }
    }
}

#[cfg(test)]
#[path = "conversation_tests.rs"]
mod tests;
