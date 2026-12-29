//! An entry of ours in a channel or thread, as it is committed: what the
//! outbox sends, and the message it shows here, stored together or not at all.

use crate::message::{ChannelPost, SendState};
use crate::thread::ThreadReplyRef;

/// One entry to commit.
#[derive(Clone)]
pub struct OwnPost {
    pub post: ChannelPost,
    /// The message shown in our own channel; `None` for an entry about another
    /// message, and for a thread reply, whose text is in the entry.
    pub shown: Option<ShownPost>,
    /// It waits for its channel's key, and fails at this time (ms) without it.
    pub waits_until: Option<i64>,
}

impl OwnPost {
    /// An entry that shows no message of its own.
    #[must_use]
    pub const fn entry(post: ChannelPost) -> Self {
        Self {
            post,
            shown: None,
            waits_until: None,
        }
    }

    /// The state it is stored in.
    #[must_use]
    pub const fn state(&self) -> SendState {
        match self.waits_until {
            Some(_) => SendState::AwaitingKey,
            None => SendState::Queued,
        }
    }
}

/// The message an [`OwnPost`] shows here. Its id, time and place are the
/// entry's.
#[derive(Clone, Default)]
pub struct ShownPost {
    pub sender: String,
    pub body: String,
    /// The message id of the message this one replies to.
    pub reply_to: Option<String>,
    /// The thread reply it shows in its channel.
    pub broadcast_of: Option<ThreadReplyRef>,
    /// The first author of a forwarded message.
    pub forwarded_from: Option<String>,
    /// The key its attachment is wrapped under. A text is sealed when it is
    /// sent, under the newest key held then.
    pub mek_generation: Option<u64>,
    pub flags: u32,
    pub attachment_json: Option<String>,
}
