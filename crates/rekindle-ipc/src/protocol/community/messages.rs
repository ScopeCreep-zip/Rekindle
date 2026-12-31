//! The channel messages: sending, editing, deleting, forwarding, history, typing, the active channel and the channel keys (plan E3.1), carried as `CommunityRequest::Messages`.

use rekindle_types::display::MekCacheEntrySnapshot;
use rekindle_types::dto::channel_message::ChannelMessageView;
use rekindle_types::dto::community_acts::ChannelPosted;
use rekindle_types::history_place::{HistoryCursor, HistoryPage};

use crate::protocol::request::{domain, redacted, request};
use crate::protocol::AgentCapability;

request! {
    /// Send a message to a channel, named by its id or its name.
    ChannelSend {
        community: String,
        channel: String,
        body: String,
        /// The message id of the message this one replies to.
        reply_to: Option<String>,
        /// The revision of the channel's draft this was typed as, as in
        /// `dm::Send`.
        draft: Option<u64>,
    },
    "ChannelSend", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ChannelPosted
}

request! {
    /// Replace the body of our message `message_id` in `channel` (a channel
    /// id; the Host finds its community).
    ChannelMessageEdit {
        channel: String,
        message_id: String,
        body: String,
    },
    "ChannelMessageEdit", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ()
}

request! {
    /// Delete our message `message_id` in `channel` (a channel id).
    #[derive(Debug)]
    ChannelMessageDelete { channel: String, message_id: String },
    "ChannelMessageDelete", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ()
}

request! {
    /// Forward the stored message `source_message` of `source_channel` (in
    /// `source_community`) into `dest_channel` of `dest_community`.
    #[derive(Debug)]
    ChannelMessageForward {
        source_community: String,
        source_channel: String,
        source_message: String,
        dest_community: String,
        dest_channel: String,
    },
    "ChannelMessageForward", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ChannelPosted
}

request! {
    /// Delete another member's message `message_id` in `channel` of
    /// `community` (`MANAGE_MESSAGES`).
    ChannelMessageAdminDelete {
        community: String,
        channel: String,
        message_id: String,
        reason: Option<String>,
    },
    "ChannelMessageAdminDelete", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// Delete up to 100 messages in `channel` of `community`
    /// (`MANAGE_MESSAGES`): how many were deleted.
    ChannelMessageBulkDelete {
        community: String,
        channel: String,
        message_ids: Vec<String>,
        reason: Option<String>,
    },
    "ChannelMessageBulkDelete", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => u32
}

request! {
    /// The composer of `channel` changed: `typing` is whether it holds
    /// text. The Host decides the starts, re-sends and stop (plan E3.4 S9).
    #[derive(Debug)]
    ChannelTyping {
        community: String,
        channel: String,
        typing: bool,
    },
    "ChannelTyping", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ()
}

request! {
    /// The channel we are in (`kind` "voice" or "text"), or none, which our
    /// presence carries.
    #[derive(Debug)]
    ChannelSetActive {
        community: String,
        channel: Option<String>,
        kind: String,
    },
    "ChannelSetActive", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ()
}

request! {
    /// The latest `limit` messages of `channel` (a channel id; the Host
    /// finds its community), only those that stand before `before` when
    /// given: our stored rows merged with the channel record's (plan E3.1
    /// E2c). Answered with a `HistoryPage` of `ChannelMessageView`.
    ChannelMessages {
        channel: String,
        limit: u32,
        before: Option<HistoryCursor>,
    },
    "ChannelMessages", Query, Authenticated, Some(AgentCapability::ChannelsHistory)
        => HistoryPage<ChannelMessageView>
}

impl std::fmt::Debug for ChannelMessages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            channel,
            limit,
            before,
        } = self;
        f.debug_struct("ChannelMessages")
            .field("channel", channel)
            .field("limit", limit)
            .field("older", &before.is_some())
            .finish()
    }
}

request! {
    /// List cached MEKs for a community.
    #[derive(Debug)]
    MekList { community: String },
    "MekList", Query, Authenticated, None
        => Vec<MekCacheEntrySnapshot>
}

request! {
    /// Rotate MEK for a channel.
    #[derive(Debug)]
    MekRotate { community: String, channel: String },
    "MekRotate", Write, Authenticated, None
        => ()
}

request! {
    /// Request a MEK from community peers (gossip broadcast).
    #[derive(Debug)]
    MekRequest {
        community: String,
        channel: String,
        generation: u64,
    },
    "MekRequest", Write, Authenticated, None
        => ()
}

// A message's words, and a moderator's reason.
redacted!(
    ChannelSend { community, channel, reply_to, draft; body },
    ChannelMessageEdit { channel, message_id; body },
    ChannelMessageAdminDelete { community, channel, message_id; reason },
    ChannelMessageBulkDelete { community, channel; message_ids, reason },
);

domain! {
    /// A channel messages request.
    ChannelMessageRequest in Community::Messages {
        ChannelSend,
        ChannelMessageEdit,
        ChannelMessageDelete,
        ChannelMessageForward,
        ChannelMessageAdminDelete,
        ChannelMessageBulkDelete,
        ChannelTyping,
        ChannelSetActive,
        ChannelMessages,
        MekList,
        MekRotate,
        MekRequest,
    }
}
