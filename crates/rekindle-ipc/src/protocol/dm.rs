//! Direct messages with one friend (plan E2.3), carried as
//! `IpcRequest::Dm`: sending, the typing report, the inbox and a
//! conversation's history.
//!
//! Each request is a type here, with its answer, its name, its lane and who
//! may send it stated once, beside it ([`Request`](super::Request)).

use rekindle_types::dto::dm::{DmInboxEntry, DmMessage};
use rekindle_types::history_place::{HistoryCursor, HistoryPage};

use super::request::{domain, request};
use super::AgentCapability::{ImHistory, ImWrite};

request! {
    /// Send a direct message to `peer_key`. `reply_to` is the parent
    /// message's client id (a UUID) when this is a reply.
    ///
    /// `draft` is the revision of the conversation's draft this was typed
    /// as. The Host empties that draft as it queues the message, and refuses
    /// with `draft::STALE` when it is not this text at this revision any
    /// more, so a repeated request sends once. `None` when there is no
    /// draft. The answer is the message as stored.
    Send { peer_key: String, body: String, reply_to: Option<String>, draft: Option<u64> },
    "DmSend", Write, Authenticated, Some(ImWrite) => DmMessage
}

/// The body is the user's words: its length only.
impl std::fmt::Debug for Send {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Send")
            .field("peer_key", &self.peer_key)
            .field("body_len", &self.body.len())
            .field("reply_to", &self.reply_to)
            .field("draft", &self.draft)
            .finish()
    }
}

request! {
    /// The draft to a peer changed: `typing` is whether it holds text. The
    /// Host decides what goes out (the start, its refresh, the idle stop).
    #[derive(Debug)]
    Typing { peer_key: String, typing: bool },
    "DmTyping", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// The latest message of each direct conversation, or of the one with
    /// `peer_key`, newest first.
    #[derive(Debug)]
    Inbox { peer_key: Option<String>, limit: u32 },
    "DmInbox", Query, Authenticated, Some(ImHistory) => Vec<DmInboxEntry>
}

request! {
    /// The newest `limit` messages with `peer_key`, only those that stand
    /// before `before` when given, oldest first.
    History { peer_key: String, limit: u32, before: Option<HistoryCursor> },
    "DmHistory", Query, Authenticated, Some(ImHistory) => HistoryPage<DmMessage>
}

/// A cursor names a place in the conversation: whether there is one only.
impl std::fmt::Debug for History {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("History")
            .field("peer_key", &self.peer_key)
            .field("limit", &self.limit)
            .field("older", &self.before.is_some())
            .finish()
    }
}

domain! {
    /// A direct-message request. The order is the wire: a request is added
    /// at the end.
    DmRequest in Dm {
        Send,
        Typing,
        Inbox,
        History,
    }
}
