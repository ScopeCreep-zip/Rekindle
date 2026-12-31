//! Changes that name a message this client does not hold yet. A reaction,
//! an edit, a removal or a delivery state can reach a client before the
//! message it is about; each waits here, in the order it came, and is
//! applied when the message arrives.

use std::collections::VecDeque;

use super::conversation::MessageChange;
use super::message::Message;

/// How many changes wait in one conversation. The oldest gives way.
pub const MOST_WAITING: usize = 256;

/// Which message a waiting change is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum About {
    /// The message `id`, of `author` when the change names one.
    Named { id: String, author: Option<String> },
    /// Our own message, by the id the outbox gave it.
    Own(String),
}

impl About {
    fn is(&self, message: &Message) -> bool {
        match self {
            Self::Named { id, author } => {
                message.id.as_deref() == Some(id)
                    && author
                        .as_ref()
                        .is_none_or(|author| message.author == *author)
            }
            Self::Own(id) => message.own && message.outbox_id() == Some(id),
        }
    }
}

/// The changes waiting in one conversation, oldest first.
#[derive(Debug, Clone, Default)]
pub struct Waiting {
    held: VecDeque<(About, MessageChange)>,
    dropped: u64,
}

impl Waiting {
    /// Keep `change` until the message it is about arrives. At the limit
    /// the oldest waiting change is dropped and counted.
    pub fn hold(&mut self, about: About, change: MessageChange) {
        if self.held.len() >= MOST_WAITING {
            self.held.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.held.push_back((about, change));
    }

    /// Take every change waiting for `message`, in the order they came.
    pub fn take(&mut self, message: &Message) -> Vec<MessageChange> {
        let mut taken = Vec::new();
        self.held.retain(|(about, change)| {
            let is = about.is(message);
            if is {
                taken.push(change.clone());
            }
            !is
        });
        taken
    }

    /// Forget what waits for `message`: what brought it holds those changes
    /// already.
    pub fn forget(&mut self, message: &Message) {
        self.held.retain(|(about, _)| !about.is(message));
    }

    /// Forget everything: what the changes were about is no longer the
    /// history held.
    pub fn clear(&mut self) {
        self.held.clear();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// How many changes gave way at the limit.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }
}

#[cfg(test)]
#[path = "waiting_tests.rs"]
mod tests;
