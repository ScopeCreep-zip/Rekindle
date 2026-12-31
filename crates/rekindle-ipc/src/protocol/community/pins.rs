//! The pins and search (plan E3.1), carried as `CommunityRequest::Pins`.

use rekindle_types::attachment::AttachmentRecordJson;
use rekindle_types::dto::channel_message::VoiceMessageAudioView;
use rekindle_types::dto::community::PinnedMessageView;

use crate::protocol::request::{domain, redacted, request};
use crate::protocol::AgentCapability;

request! {
    /// A channel's pinned messages.
    #[derive(Debug)]
    ChannelPins {
        community: String,
        channel_id: String,
    },
    "ChannelPins", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<PinnedMessageView>
}

request! {
    /// Pin a channel message (`MANAGE_MESSAGES`).
    #[derive(Debug)]
    MessagePin {
        community: String,
        channel_id: String,
        message_id: String,
    },
    "MessagePin", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Unpin a channel message (`MANAGE_MESSAGES`).
    #[derive(Debug)]
    MessageUnpin {
        community: String,
        channel_id: String,
        message_id: String,
    },
    "MessageUnpin", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Pin or unpin an attachment, exempting it from cache eviction
    /// (`MANAGE_COMMUNITY`).
    #[derive(Debug)]
    AttachmentPin {
        community: String,
        attachment_id: String,
        pinned: bool,
    },
    "AttachmentPin", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Upload the file at `path` (absolute, the shell's pick) to a channel:
    /// the new attachment id. Never an agent's: the Host would read a local
    /// file (plan E5.1).
    AttachmentUpload {
        community: String,
        channel_id: String,
        path: String,
    },
    "AttachmentUpload", Write, Authenticated, None
        => String
}

request! {
    /// Download an attachment to `path` (absolute, the shell's pick). Never
    /// an agent's: the Host would write a local file (plan E5.1).
    AttachmentDownload {
        community: String,
        channel_id: String,
        attachment_id: String,
        path: String,
    },
    "AttachmentDownload", Write, Authenticated, None
        => ()
}

request! {
    /// The stored record of an attachment (its name, size, where it was
    /// saved).
    #[derive(Debug)]
    AttachmentInfo {
        community: String,
        channel_id: String,
        attachment_id: String,
    },
    "AttachmentInfo", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Option<AttachmentRecordJson>
}

request! {
    /// Send a recorded voice message: the new attachment id.
    /// The recording is mono PCM (little-endian `f32` at
    /// `rekindle_files::voice_note::INPUT_SAMPLE_RATE`); the Host encodes
    /// it as Ogg Opus (plan E5.1).
    VoiceMessageSend {
        community: String,
        channel_id: String,
        pcm: Vec<u8>,
    },
    "VoiceMessageSend", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => String
}

request! {
    /// A voice message's audio bytes, fetched into the chunk cache.
    #[derive(Debug)]
    VoiceMessageAudio {
        community: String,
        channel_id: String,
        attachment_id: String,
    },
    "VoiceMessageAudio", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => VoiceMessageAudioView
}

request! {
    /// Full-text search over the stored messages.
    MessageSearch {
        #[serde(with = "rekindle_types::wire_json")]
        request: rekindle_types::search::MessageSearch,
    },
    "MessageSearch", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => rekindle_types::search::SearchResult
}

impl std::fmt::Debug for MessageSearch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { request } = self;
        f.debug_struct("MessageSearch")
            .field("query", &request.query.len())
            .field("limit", &request.limit)
            .finish_non_exhaustive()
    }
}

// A path names the OS user, and a voice message is what someone said.
redacted!(
    AttachmentUpload { community, channel_id; path },
    AttachmentDownload { community, channel_id, attachment_id; path },
    VoiceMessageSend { community, channel_id; pcm },
);

domain! {
    /// A pins and search request.
    PinRequest in Community::Pins {
        ChannelPins,
        MessagePin,
        MessageUnpin,
        AttachmentPin,
        AttachmentUpload,
        AttachmentDownload,
        AttachmentInfo,
        VoiceMessageSend,
        VoiceMessageAudio,
        MessageSearch,
    }
}
