//! What the user has read, in a conversation of any kind, carried as
//! `IpcRequest::Reading`.

use rekindle_types::read_position::{MessageRef, Seen};
use rekindle_types::subscription_events::ConversationRef;
use serde::{Deserialize, Serialize};

use crate::message::SecurityLevel;
use crate::protocol::{AgentCapability, Lane};

/// A request about what was read.
#[derive(Clone, Serialize, Deserialize)]
pub enum ReadingRequest {
    /// The user saw `seen` of `conversation`. A frontend names the messages it
    /// showed; it never asks for what was jumped over.
    MarkRead {
        conversation: ConversationRef,
        seen: Seen,
    },
    /// Mark `conversation` unread from the message `from` on, on every device.
    MarkUnread {
        conversation: ConversationRef,
        from: MessageRef,
    },
    /// What is unread now, in every conversation that has something unread
    /// (`Vec<UnreadIn>`). `UnreadChanged` tells each later change.
    UnreadList,
}

impl ReadingRequest {
    /// The variant name, without its fields.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.class().0
    }

    pub(crate) fn class(&self) -> (&'static str, Lane, SecurityLevel) {
        let (name, lane) = match self {
            Self::MarkRead { .. } => ("MarkRead", Lane::Write),
            Self::MarkUnread { .. } => ("MarkUnread", Lane::Write),
            Self::UnreadList => ("UnreadList", Lane::Query),
        };
        (name, lane, SecurityLevel::Authenticated)
    }

    /// The conversation it is about; `None` when it is about all of them.
    #[must_use]
    pub const fn conversation(&self) -> Option<&ConversationRef> {
        match self {
            Self::MarkRead { conversation, .. } | Self::MarkUnread { conversation, .. } => {
                Some(conversation)
            }
            Self::UnreadList => None,
        }
    }

    /// The capability an `Agent`-level sender needs. Reading a direct
    /// conversation can send its peer a receipt, so it writes there. The list
    /// names whom we talk to, as the direct history does.
    #[must_use]
    pub const fn agent_capability(&self) -> AgentCapability {
        match self.conversation() {
            Some(ConversationRef::Channel { .. } | ConversationRef::Thread { .. }) => {
                AgentCapability::CommunitiesRead
            }
            Some(ConversationRef::Dm { .. } | ConversationRef::GroupDm { .. }) => {
                AgentCapability::ImWrite
            }
            None => AgentCapability::ImHistory,
        }
    }
}

/// The name and how much was seen: who is talked to, and which messages were
/// read, reach no log.
impl std::fmt::Debug for ReadingRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct(self.name());
        if let Self::MarkRead { seen, .. } = self {
            match seen {
                Seen::Messages(messages) => shown.field("messages", &messages.len()),
                Seen::Everything => shown.field("everything", &true),
            };
        }
        shown.finish_non_exhaustive()
    }
}
