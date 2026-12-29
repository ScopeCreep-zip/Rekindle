//! Agent capabilities (plan D1): the closed vocabulary an `Agent`-level
//! connection is scoped by, in Slack's `resource:action` form
//! (docs.slack.dev/reference/scopes: `channels:read`, `channels:history`,
//! `chat:write`, `im:history`, …). An agent may send a request above `Open`
//! only when its registration holds the request's capability; a request
//! with none (key material, identity moves, shutdown, administration) is
//! never delegated to an agent.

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
        use AgentCapability as C;
        match self {
            // Explicit subjects use their domain's read scope. Selection
            // follows a local shell window and can move between domains.
            Self::InfoviewGet {
                subject: crate::protocol::InfoviewSubject::Community { .. },
                ..
            } => Some(C::CommunitiesRead),
            Self::InfoviewGet {
                subject: crate::protocol::InfoviewSubject::GroupDm { .. },
                ..
            } => Some(C::ImHistory),
            Self::InfoviewGet {
                subject: crate::protocol::InfoviewSubject::Selection,
                ..
            } => None,
            Self::PresenceGet
            | Self::GameTotalsGet
            | Self::HiddenGamesGet
            | Self::InstalledGamesGet
            | Self::ProfileBioGet
            | Self::AvatarGet { .. } => {
                Some(C::IdentityRead)
            }
            Self::NetworkStatus | Self::NetworkPeers => Some(C::NetworkRead),
            Self::Subscribe { .. } | Self::Unsubscribe { .. } => Some(C::EventsRead),
            Self::FriendGameTotalsGet { .. }
            | Self::FriendBioGet { .. }
            | Self::ActivityList { .. }
            | Self::InfoviewGet { .. } => Some(C::FriendsRead),
            Self::Friend(request) => request.agent_capability(),
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverPostSkippingLocalPermission { .. }
            | Self::WebdriverHoldGovernanceOps { .. }
            | Self::WebdriverReleaseGovernanceOps { .. } => None,
            Self::Community(request) => request.agent_capability(),
            Self::Transfer(request) => request.agent_capability(),
            Self::Servers(request) => request.agent_capability(),
            Self::Lobby(request) => request.agent_capability(),
            Self::GroupDm(request) => request.agent_capability(),
            Self::GroupCall(_) => Some(C::VoiceWrite),
            Self::Dm(request) => request.agent_capability(),
            Self::Outbox(request) => request.agent_capability(),
            Self::Disappearing(request) => request.agent_capability(),
            Self::GameInviteSend { .. } => Some(C::ImWrite),
            Self::Reading(request) => Some(request.agent_capability()),
            Self::PresenceSet { .. }
            | Self::PresenceSetMessage { .. }
            | Self::GamePresenceSet { .. }
            | Self::GamePresenceClear => Some(C::PresenceWrite),
            Self::VoiceJoin { .. } | Self::VoiceLeave => Some(C::VoiceWrite),
            Self::Identity(request) => request.agent_capability(),
            Self::Factor(request) => request.agent_capability(),
            Self::Node(request) => request.agent_capability(),
            Self::QuickWipe(request) => request.agent_capability(),
            Self::Skin(request) => request.agent_capability(),
            Self::PermissionCatalogue
            // A commit runs the request the gate held, which passed this
            // caller's capability check when it was selected.
            | Self::IntentCommit { .. }
            | Self::IntentListHeld
            | Self::IntentCancel { .. }
            // An undo's inverse passes this check on its own at the gate.
            | Self::Undo { .. }
            | Self::PrekeyStatus
            // Our name, our picture, the audit log and the system browser
            // are the user's own, never an agent's.
            | Self::ProfileSetNickname { .. }
            | Self::ProfileSetBio { .. }
            // Whether we tell friends what we read is the user's own.
            | Self::SetReadReceiptsEnabled { .. }
            // So is whether friends see our game time.
            | Self::SetShareGameTotals { .. }
            // And whether we scan for games, which friends see, and which
            // games are never shown.
            | Self::SetGameDetection { .. }
            | Self::SetShareCurrentGame { .. }
            // And when auto-away shows us Away.
            | Self::SetAutoAway { .. }
            // And whether we keep a log of what friends did.
            | Self::SetKeepActivityLog { .. }
            | Self::MediaDevicesGet
            | Self::SetMediaDevice { .. }
            | Self::GameHide { .. }
            | Self::GameUnhide { .. }
            | Self::ProfileSetAvatar { .. }
            | Self::AuditVerify
            | Self::AuditExport { .. }
            | Self::LinkOpen { .. }
            // No agent starts a process on the user's machine.
            | Self::GameLaunch { .. }
            | Self::AgentRegister { .. }
            | Self::AgentRevoke { .. }
            // One local search reads friends, members, direct history and
            // the user's held files at once, more than any one read
            // capability grants.
            | Self::LocalSearch { .. }
            // What the user typed and did not send, what they follow, and
            // what is on their screen, are nobody else's.
            | Self::Following(_)
            | Self::Draft(_)
            | Self::Workspace(_)
            | Self::PolicyReload => None,
        }
    }
}

#[cfg(test)]
#[path = "capability_tests.rs"]
mod tests;
