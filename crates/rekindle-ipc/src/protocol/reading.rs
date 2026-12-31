//! What the user has read, in a conversation of any kind, carried as
//! `IpcRequest::Reading`.
//!
//! Who is talked to, and which messages were read, reach no log.

use rekindle_types::read_position::{MessageRef, Seen};
use rekindle_types::subscription_events::{ConversationRef, UnreadIn};

use super::request::{domain, request};
use super::AgentCapability;

/// What an agent needs to change what was read of `conversation`. Reading a
/// direct conversation can send its peer a receipt, so it writes there.
const fn to_mark(conversation: &ConversationRef) -> AgentCapability {
    match conversation {
        ConversationRef::Channel { .. } | ConversationRef::Thread { .. } => {
            AgentCapability::CommunitiesRead
        }
        ConversationRef::Dm { .. } | ConversationRef::GroupDm { .. } => AgentCapability::ImWrite,
    }
}

request! {
    /// The user saw `seen` of `conversation`. A frontend names the messages it
    /// showed; it never asks for what was jumped over.
    MarkRead { conversation: ConversationRef, seen: Seen },
    "MarkRead", Write, Authenticated, Some(AgentCapability::ImWrite) => (),
    |read| Some(to_mark(&read.conversation))
}

request! {
    /// Mark `conversation` unread from the message `from` on, on every device.
    MarkUnread { conversation: ConversationRef, from: MessageRef },
    "MarkUnread", Write, Authenticated, Some(AgentCapability::ImWrite) => (),
    |unread| Some(to_mark(&unread.conversation))
}

request! {
    /// What is unread now, in every conversation that has something unread.
    /// `UnreadChanged` tells each later change. The list names whom we talk
    /// to, as the direct history does.
    #[derive(Debug)]
    UnreadList,
    "UnreadList", Query, Authenticated, Some(AgentCapability::ImHistory) => Vec<UnreadIn>
}

impl std::fmt::Debug for MarkRead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct("MarkRead");
        match &self.seen {
            Seen::Messages(messages) => shown.field("messages", &messages.len()),
            Seen::Everything => shown.field("everything", &true),
        };
        shown.finish_non_exhaustive()
    }
}

impl std::fmt::Debug for MarkUnread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MarkUnread").finish_non_exhaustive()
    }
}

domain! {
    /// A request about what was read. The order is the wire: a request is
    /// added at the end.
    ReadingRequest in Reading {
        MarkRead,
        MarkUnread,
        UnreadList,
    }
}
