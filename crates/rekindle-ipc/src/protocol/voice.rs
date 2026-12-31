//! Our own voice session, carried as `IpcRequest::Voice`: joining a channel,
//! leaving it, what we are in, and our own mute and deafen.
//!
//! We are in one channel at a time, so only a join names one.

use serde::{Deserialize, Serialize};

use super::request::{domain, request};
use super::AgentCapability;

/// The voice session we are in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnVoiceView {
    /// The community's anchor.
    pub community: String,
    /// The channel's id.
    pub channel: String,
    pub muted: bool,
    pub deafened: bool,
}

request! {
    /// Join a voice channel, leaving the one we are in.
    #[derive(Debug)]
    Join { community: String, channel: String, muted: bool, deafened: bool },
    "VoiceJoin", Write, Authenticated, Some(AgentCapability::VoiceWrite) => OwnVoiceView
}

request! {
    /// Leave the voice channel; the session that ended is the answer.
    /// Refused with 409 when we are in none.
    #[derive(Debug)]
    Leave,
    "VoiceLeave", Write, Authenticated, Some(AgentCapability::VoiceWrite) => OwnVoiceView
}

request! {
    /// The session we are in, if any.
    #[derive(Debug)]
    Status,
    "VoiceStatus", Query, Authenticated, Some(AgentCapability::VoiceWrite) => Option<OwnVoiceView>
}

request! {
    /// Mute or unmute ourselves. Refused with 409 when we are in no channel.
    #[derive(Debug)]
    SetMuted { muted: bool },
    "VoiceSetMuted", Write, Authenticated, Some(AgentCapability::VoiceWrite) => OwnVoiceView
}

request! {
    /// Deafen or undeafen ourselves. Refused with 409 when we are in no
    /// channel.
    #[derive(Debug)]
    SetDeafened { deafened: bool },
    "VoiceSetDeafened", Write, Authenticated, Some(AgentCapability::VoiceWrite) => OwnVoiceView
}

domain! {
    /// A request about our own voice session. The order is the wire: a
    /// request is added at the end.
    VoiceRequest in Voice {
        Join,
        Leave,
        Status,
        SetMuted,
        SetDeafened,
    }
}
