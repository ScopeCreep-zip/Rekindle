//! Changes to what every frontend of this identity shares: its sessions, its
//! unsent text and the threads it follows.
//!
//! These name what changed and never carry it. The Host holds the sessions
//! and the drafts; a frontend that is behind asks for them, so a journaled
//! event never becomes a second copy of either.

use serde::{Deserialize, Serialize};

use super::ConversationContext;

/// Something with messages, unread state and a draft of its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ConversationRef {
    Channel { community: String, channel: String },
    Thread { community: String, thread: String },
    Dm { peer_key: String },
    GroupDm { group_id: String },
}

impl ConversationRef {
    #[must_use]
    pub fn channel(community: &str, channel: &str) -> Self {
        Self::Channel {
            community: community.to_owned(),
            channel: channel.to_owned(),
        }
    }

    #[must_use]
    pub fn thread(community: &str, thread: &str) -> Self {
        Self::Thread {
            community: community.to_owned(),
            thread: thread.to_owned(),
        }
    }

    #[must_use]
    pub fn dm(peer_key: &str) -> Self {
        Self::Dm {
            peer_key: peer_key.to_owned(),
        }
    }

    #[must_use]
    pub fn group(group_id: &str) -> Self {
        Self::GroupDm {
            group_id: group_id.to_owned(),
        }
    }

    /// The community it belongs to; `None` for a direct conversation.
    #[must_use]
    pub fn community(&self) -> Option<&str> {
        match self {
            Self::Channel { community, .. } | Self::Thread { community, .. } => Some(community),
            Self::Dm { .. } | Self::GroupDm { .. } => None,
        }
    }
}

impl From<&ConversationContext> for ConversationRef {
    fn from(direct: &ConversationContext) -> Self {
        match direct {
            ConversationContext::Dm { peer_key } => Self::dm(peer_key),
            ConversationContext::GroupDm { group_id } => Self::group(group_id),
        }
    }
}

/// A change to the shared workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum WorkspaceEvent {
    /// A session is at `revision` now. A frontend one revision behind applies
    /// nothing from here: it asks for the change, or for the whole session
    /// when it missed one.
    /// Triggered by: the Host accepting a change to the session.
    SessionChanged { session: String, revision: u64 },
    /// A session was created, renamed or deleted: the list is out of date.
    /// Triggered by: the Host's session list changing.
    #[serde(rename = "sessionsChanged")]
    SessionListStale,
    /// The stored draft of a conversation is at `revision` now. A frontend that
    /// made this revision ignores it.
    /// Triggered by: a frontend saving, clearing or sending a draft.
    DraftChanged {
        conversation: ConversationRef,
        revision: u64,
    },
    /// A thread is followed now, or no longer.
    /// Triggered by: the user's choice, or a reply that is a reason to follow.
    ThreadFollowChanged {
        community: String,
        thread_id: String,
        following: bool,
    },
}
