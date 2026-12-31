//! Typing indicator events, in a conversation of any kind.
//!
//! Typing is ephemeral and decided in the backend: a start lapses after
//! 5 seconds without a refresh (`rekindle_events::typing`). `Started`
//! fires once per typing burst, `Stopped` on the typist's stop, their
//! message, or the lapse; frontends keep no timer.

use serde::{Deserialize, Serialize};

use super::ConversationRef;

/// Typing indicator events.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum TypingEvent {
    /// Someone started typing.
    /// Triggered by: gossip `TypingIndicator`, a 1:1 `TypingIndicator { typing: true }`,
    /// or 0x0401 inside a group member's `GroupContent` hint.
    ///
    /// `name` is the Host's name for the typist (plan E3.4 S9): in a
    /// channel the name on their verified member card, in a DM or group DM
    /// the name our friendship holds, else their key's short fingerprint.
    /// Never empty and never a raw key; frontends show it as given.
    Started {
        context: ConversationRef,
        who: String,
        name: String,
    },
    /// Someone stopped typing (expired or explicit).
    /// Triggered by: the backend's expiry, a 1:1 `TypingIndicator { typing: false }`,
    /// or the typist's message arriving.
    Stopped {
        context: ConversationRef,
        who: String,
    },
}

impl TypingEvent {
    /// Where the typing is happening.
    #[must_use]
    pub const fn context(&self) -> &ConversationRef {
        match self {
            Self::Started { context, .. } | Self::Stopped { context, .. } => context,
        }
    }
}
