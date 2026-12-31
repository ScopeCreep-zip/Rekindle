//! Agent capabilities (plan D1): the closed vocabulary an `Agent`-level
//! connection is scoped by, in Slack's `resource:action` form
//! (docs.slack.dev/reference/scopes: `channels:read`, `channels:history`,
//! `chat:write`, `im:history`, …). An agent may send a request above `Open`
//! only when its registration holds the request's capability; a request
//! with none (key material, identity moves, shutdown, administration) is
//! never delegated to an agent.

use super::domains::of_domain;
use super::IpcRequest;

/// One agent capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentCapability {
    /// The identity's public profile (`IdentityShow`).
    IdentityRead,
    /// Network state (`NetworkStatus`, `NetworkPeers`).
    NetworkRead,
    /// The event stream (`Subscribe`, `Unsubscribe`).
    EventsRead,
    FriendsRead,
    FriendsWrite,
    /// Communities, their channels, roles, bans and invites, as listed.
    CommunitiesRead,
    /// Create, join and leave communities; create and change channels,
    /// roles and invites.
    CommunitiesWrite,
    /// Admit, refuse, kick, ban, time out, assign roles.
    ModerationWrite,
    /// Channel message history.
    ChannelsHistory,
    /// Send channel messages.
    ChatWrite,
    /// Direct message history.
    ImHistory,
    /// Send direct messages and typing.
    ImWrite,
    PresenceWrite,
    VoiceWrite,
}

impl AgentCapability {
    /// Every capability.
    pub const ALL: &[Self] = &[
        Self::IdentityRead,
        Self::NetworkRead,
        Self::EventsRead,
        Self::FriendsRead,
        Self::FriendsWrite,
        Self::CommunitiesRead,
        Self::CommunitiesWrite,
        Self::ModerationWrite,
        Self::ChannelsHistory,
        Self::ChatWrite,
        Self::ImHistory,
        Self::ImWrite,
        Self::PresenceWrite,
        Self::VoiceWrite,
    ];

    /// The capability's wire name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::IdentityRead => "identity:read",
            Self::NetworkRead => "network:read",
            Self::EventsRead => "events:read",
            Self::FriendsRead => "friends:read",
            Self::FriendsWrite => "friends:write",
            Self::CommunitiesRead => "communities:read",
            Self::CommunitiesWrite => "communities:write",
            Self::ModerationWrite => "moderation:write",
            Self::ChannelsHistory => "channels:history",
            Self::ChatWrite => "chat:write",
            Self::ImHistory => "im:history",
            Self::ImWrite => "im:write",
            Self::PresenceWrite => "presence:write",
            Self::VoiceWrite => "voice:write",
        }
    }

    /// The capability a wire name names, if any.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.as_str() == name)
    }
}

impl IpcRequest {
    /// The capability an `Agent`-level sender needs for this request, or
    /// `None` when no agent may send it. Requests that need only `Open`
    /// clearance are not capability-checked.
    #[must_use]
    pub fn agent_capability(&self) -> Option<AgentCapability> {
        of_domain!(self, request => request.agent_capability(), {
            Self::Subscribe { .. } | Self::Unsubscribe { .. } => Some(AgentCapability::EventsRead),
            // A commit runs the request the gate held, which passed this
            // caller's capability check when it was selected, and an undo's
            // inverse passes it on its own at the gate.
            Self::IntentCommit { .. }
            | Self::IntentCancel { .. }
            | Self::Undo { .. } => None,
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverPostSkippingLocalPermission { .. }
            | Self::WebdriverHoldGovernanceOps { .. }
            | Self::WebdriverReleaseGovernanceOps { .. } => None,
        })
    }
}

#[cfg(test)]
#[path = "capability_tests.rs"]
mod tests;
