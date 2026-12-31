//! Errors for Phase 19 channel-messaging ops.
//!
//! Each variant maps to a failure mode in send / receive / threads /
//! reactions / expressions / mentions. The `Adapter` variant wraps
//! src-tauri adapter failures (Veilid attach loss, SQLite failure,
//! signing errors) as opaque strings — the crate never types these
//! directly.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ChannelError {
    /// Which community or channel an error is about is for `Debug` alone: its
    /// message reaches the user, who is shown no record id.
    #[error("community not found")]
    CommunityNotFound(String),

    #[error("channel not found")]
    ChannelNotFound(String),

    #[error("identity secret not available")]
    IdentitySecretUnavailable,

    #[error("no pseudonym key for the community")]
    PseudonymKeyMissing(String),

    #[error("no MEK available for the channel")]
    MekMissing { community: String, channel: String },

    #[error("permission denied: {0}")]
    PermissionDenied(String),

    /// We were removed from the community (plan E3.2 S9 own removal): it is
    /// read-only history; rejoining takes a new invite.
    #[error("you were {} this community", if *banned { "banned from" } else { "removed from" })]
    Removed { banned: bool },

    #[error("slowmode active — wait {}s before sending again", wait_ms.div_ceil(1000))]
    SlowmodeActive { wait_ms: u64 },

    /// A post to a forum channel that opens no thread.
    #[error("forum channels accept posts only through thread creation")]
    ForumChannel,

    #[error("message body exceeds max size ({size} > {max})")]
    BodyTooLarge { size: usize, max: usize },

    /// An outbox entry no sealed page holds alone (plan E3.3).
    #[error("channel entry exceeds max size ({size} > {max})")]
    EntryTooLarge { size: usize, max: usize },

    #[error("invalid invite/thread/expression id: {0}")]
    InvalidId(String),

    /// A forum post the forum does not take (plan E3.3, FT1).
    #[error("forum post refused: {0}")]
    InvalidForumPost(String),

    #[error("encrypt failed: {0}")]
    Encrypt(String),

    #[error("decrypt failed: {0}")]
    Decrypt(String),

    #[error("encoding error: {0}")]
    Encoding(String),

    #[error("storage error: {0}")]
    Storage(String),

    /// The draft being sent is not the one stored any more; nothing is sent.
    #[error("the draft changed before it was sent")]
    StaleDraft,

    #[error("adapter error: {0}")]
    Adapter(String),

    /// An edit or a delete the rules refuse (plan E3.3 E1–E3).
    #[error("message change refused: {0}")]
    ChangeRefused(crate::changes::ChangeRefusal),
}

impl ChannelError {
    /// Convenience constructor for src-tauri adapter impls so they can
    /// surface tauri/veilid/sqlite errors through one variant without
    /// the crate having to know about those types.
    pub fn adapter(msg: impl Into<String>) -> Self {
        Self::Adapter(msg.into())
    }
}
