//! Unsent text. A conversation has one draft, which the Host keeps and every
//! terminal and window shares.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::subscription_events::{ConversationRef, SubscriptionEvent, WorkspaceEvent};

/// Unsent text, where the caret is, and the message it answers.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub text: String,
    /// The caret, in characters from the start.
    pub caret: u32,
    pub reply_to: Option<String>,
}

/// Never the text: a draft is message content.
impl fmt::Debug for Draft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Draft")
            .field("characters", &self.text.chars().count())
            .field("caret", &self.caret)
            .field("replies", &self.reply_to.is_some())
            .finish()
    }
}

impl Draft {
    /// Whether there is nothing here to keep.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.reply_to.is_none()
    }

    /// Whether both would be sent alike. The caret is not part of a message.
    #[must_use]
    pub fn says_the_same(&self, other: &Self) -> bool {
        self.text == other.text && self.reply_to == other.reply_to
    }

    /// Whether there is something to send: more than whitespace.
    #[must_use]
    pub fn is_sendable(&self) -> bool {
        !self.text.trim().is_empty()
    }
}

/// A draft as the Host holds it. Saving, clearing and sending each raise
/// `revision` by one, and a cleared draft keeps it, so a conversation never has
/// one revision twice. At 0 nothing was ever typed there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredDraft {
    pub draft: Draft,
    pub revision: u64,
}

/// A message being sent that was typed as the draft of its conversation. It is
/// queued only while the draft is still `sent`, which is emptied with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentDraft {
    pub conversation: ConversationRef,
    pub sent: StoredDraft,
}

impl SentDraft {
    /// The draft at `revision`, when the message names one.
    #[must_use]
    pub fn at(
        revision: Option<u64>,
        conversation: ConversationRef,
        body: &str,
        reply_to: Option<&str>,
    ) -> Option<Self> {
        revision.map(|revision| Self {
            conversation,
            sent: StoredDraft {
                draft: Draft {
                    text: body.to_owned(),
                    caret: 0,
                    reply_to: reply_to.map(str::to_owned),
                },
                revision,
            },
        })
    }

    /// What every frontend is told once the message is queued.
    #[must_use]
    pub fn emptied(self) -> SubscriptionEvent {
        SubscriptionEvent::Workspace(WorkspaceEvent::DraftChanged {
            conversation: self.conversation,
            revision: self.sent.revision.saturating_add(1),
        })
    }
}

/// The status of a refused send whose draft is not the one the Host holds. It
/// was sent, cleared or changed before: the sender reads it to learn which.
pub const STALE: u32 = 412;

/// What became of saving a draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DraftSaved {
    /// It is stored at this revision.
    At(u64),
    /// Another terminal or window saved since the copy this one was made
    /// from. Nothing was written; this is what is stored.
    Stale(StoredDraft),
}
