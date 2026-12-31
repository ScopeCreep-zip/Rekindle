//! Architecture §22 — thread metadata broadcast over the
//! `ThreadCreated` control envelope. Wire shape preserved from the
//! pre-migration JSON-over-envelope form.

use serde::{Deserialize, Serialize};

use crate::attention::Unread;
use crate::history_place::HistoryPlace;
use crate::message::SendState;
use crate::read_position::MessageRef;

/// The reply id exposed to readers within a thread. The verified author
/// is a hex pseudonym, so the first colon unambiguously separates it from
/// the author-chosen wire id.
#[must_use]
pub fn thread_reply_key(author: &str, message_id: &str) -> String {
    format!("{author}:{message_id}")
}

/// The wire id in a [`thread_reply_key`] of `author`'s; `None` when `key`
/// names no reply of theirs.
#[must_use]
pub fn thread_reply_id<'a>(author: &str, key: &'a str) -> Option<&'a str> {
    key.strip_prefix(author)?.strip_prefix(':')
}

/// The thread reply a channel post repeats ("also send to channel"). Both are
/// by one author. An entry and a stored row hold the author's own id of the
/// reply; a frontend is given its [`thread_reply_key`] ([`Self::keyed`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadReplyRef {
    pub thread_id: String,
    pub message_id: String,
}

impl ThreadReplyRef {
    /// The same reply as a frontend names it, `author` being who wrote it.
    #[must_use]
    pub fn keyed(&self, author: &str) -> Self {
        Self {
            thread_id: self.thread_id.clone(),
            message_id: thread_reply_key(author, &self.message_id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadInfo {
    /// 16 random bytes as 32 lowercase hex.
    pub id: String,
    /// The parent channel's id, in the same form.
    pub channel_id: String,
    /// What to call it: its title, or how its first message begins.
    pub name: String,
    /// The message it is about.
    pub starter: MessageRef,
    /// Hex-encoded creator pseudonym.
    pub creator_pseudonym: String,
    /// Forum-channel tag this thread is filed under, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forum_tag: Option<String>,
    pub created_at: u64,
    pub archived: bool,
    /// Architecture §22 line 2675 — auto-archive timeout in seconds
    /// (typically 60m / 24h / 3d / 1w).
    pub auto_archive_seconds: u32,
    pub last_message_at: u64,
    pub message_count: u32,
}

/// A thread the user follows, as the Threads view lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowedThread {
    pub community: String,
    pub thread_id: String,
    /// `None` while its community has not loaded.
    pub name: Option<String>,
    /// Where its last reply stands: the cursor of the page before this one.
    pub place: HistoryPlace,
    pub unread: Unread,
}

/// The `ThreadSend` answer: our reply's id and its delivery state (D22's
/// `SendState`): `queued` in our durable `channel_post` outbox when the Host
/// answers; `ChannelSendStatus` names each later change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadReplyOutcome {
    pub message_id: String,
    pub send_state: SendState,
    /// The channel's copy, when one was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_copy: Option<ChannelCopy>,
}

/// The copy of a reply in its channel, queued together with the reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelCopy {
    pub message_id: String,
    pub send_state: SendState,
}

/// The `CreateForumPost` answer: the thread exists and its starter is in
/// our outbox (`starter`: its `SendState`, `queued` when the Host answers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForumPostCreated {
    pub thread_id: String,
    pub starter_message_id: String,
    pub starter: SendState,
}

#[cfg(test)]
#[path = "thread_tests.rs"]
mod tests;
