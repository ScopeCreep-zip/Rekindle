//! Subscription event types — the complete set of signals emitted to consumers.
//!
//! Each domain has its own module with a self-describing enum. The top-level
//! [`SubscriptionEvent`] wraps them all. Consumers pattern-match on the
//! outer enum to route by domain, then on the inner enum to handle specifics.
//!
//! Every `ControlPayload` (rekindle-codec) variant and every inbound 1:1 kind
//! maps to exactly one event. No Veilid types cross this boundary.

mod call;
mod channel;
mod crypto;
mod friend;
mod governance;
mod group_dm;
mod membership;
mod network;
mod notification;
mod presence;
mod scope;
mod social;
mod stream;
mod system;
mod transfer;
mod typing;
mod voice;

pub use call::{CallEvent, CallParticipant, DirectCallInfo};
pub use channel::{ChannelMessageEvent, ConversationContext};
pub use crypto::CryptoEvent;
pub use friend::FriendEvent;
pub use governance::{GovernanceEvent, OpPublicationState, OpQuarantineReason};
pub use group_dm::{GroupDmEvent, GroupDmMember};
pub use membership::MembershipEvent;
pub use network::{
    NetworkEvent, OwnRecordsPhase, OwnRouteClass, OwnRouteDownSet, OwnRouteOutage,
    RouteAvailability, RoutePauseCause,
};
pub use notification::{alert_id, AlertSubject, NotificationEvent};
pub use presence::{GameActivity, PresenceEvent, PresenceSnapshot};
pub use scope::EventScope;
pub use social::SocialEvent;
pub use stream::{Cursor, Sequenced, StopReason, StreamFrame};
pub use system::SystemEvent;
pub use transfer::TransferEvent;
pub use typing::{TypingContext, TypingEvent};
pub use voice::{
    JoinHandshake, LinkMeasurement, VoiceEvent, VoiceMediaReady, VoiceParticipant, VoiceScope,
};

use serde::{Deserialize, Serialize};

/// Top-level subscription event. Every signal the subscription manager
/// emits is one of these. Consumers receive them via
/// `SubscriptionManager::subscribe()`.
/// The family tag is external so it works in postcard and the webview's
/// camelCase JSON. Fields that need the webview's tagged or sparse JSON
/// shape use [`crate::wire_json`] on the bus.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SubscriptionEvent {
    /// Channel message lifecycle (new, edited, deleted, pinned, thread).
    ChannelMessage(#[serde(with = "crate::wire_json")] ChannelMessageEvent),
    /// Typing indicators (channel and DM).
    Typing(TypingEvent),
    /// Member presence changes (online, away, game activity).
    Presence(PresenceEvent),
    /// Community membership lifecycle (join, leave, ban, kick, timeout, roles).
    Membership(#[serde(with = "crate::wire_json")] MembershipEvent),
    /// Friend lifecycle (request, accept, reject, remove).
    Friend(FriendEvent),
    /// Group-DM lifecycle (invite, join, leave, key rotation, send state).
    GroupDm(GroupDmEvent),
    /// Cryptographic key events (MEK rotation, MEK request, MEK transfer).
    Crypto(CryptoEvent),
    /// Voice channel activity (join, leave, mute, roster).
    Voice(VoiceEvent),
    /// Community governance changes (metadata, channels, roles, invites, permissions).
    Governance(GovernanceEvent),
    /// Social features (reactions, pins, threads, events, game servers).
    Social(SocialEvent),
    /// Call signalling — ring, answer, decline, media state. Not a
    /// message: it shared the desktop's chat channel only because that
    /// was the one channel available to put it on.
    Call(CallEvent),
    /// Device-level notifications to surface to the user — an
    /// incoming call, an app update, a message worth a sound.
    Notification(NotificationEvent),
    /// Network and infrastructure events (attachment, routes, watches).
    Network(NetworkEvent),
    /// System-level signals (announcements, raid alerts, kicked, sync, bootstrap).
    System(SystemEvent),
    /// File transfers (plan E7.2 G12): state changes and finished downloads.
    Transfer(TransferEvent),
    /// Unread count changed for a specific context.
    UnreadChanged { context: UnreadContext, count: u32 },
    /// The backend began an action that needs the user's review (plan
    /// D3.3): any connection of the identity renders it and commits it.
    /// `hold_id` is the publication id of a review the backend holds
    /// ([`crate::intent::HeldReview::hold_id`]); `None` for a review a
    /// window started itself.
    IntentPending {
        review: crate::intent::IntentReview,
        hold_id: Option<crate::intent::IntentId>,
    },
    /// The complete set of reviews the backend holds for this identity,
    /// unexpired and uncommitted, empty included (plan E3.2 S7d-keys.10):
    /// handed to a window on subscribe and resume, and published live
    /// when a backend hold is replaced. It replaces the set the window held.
    HeldReviews(Vec<crate::intent::HeldReview>),
}

/// Context for unread count changes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum UnreadContext {
    Channel { community: String, channel: String },
    Dm { peer_key: String },
    FriendRequests,
}

// ── Subscription filtering ─────────────────────────────────────────────

/// Type-safe event category for subscription filtering.
///
/// Maps 1:1 to `SubscriptionEvent` discriminants. No string matching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EventCategory {
    ChannelMessage,
    Typing,
    Presence,
    Membership,
    Friend,
    GroupDm,
    Crypto,
    Voice,
    Governance,
    Social,
    Call,
    Notification,
    Network,
    System,
    Transfer,
    UnreadChanged,
    Intent,
    /// A window's held-review snapshot (never journaled, so no filter
    /// ever matches it on a stream).
    HeldReviews,
}

impl EventCategory {
    /// Every category, for subscribers that want all of them.
    pub const ALL: [Self; 18] = [
        Self::ChannelMessage,
        Self::Typing,
        Self::Presence,
        Self::Membership,
        Self::Friend,
        Self::GroupDm,
        Self::Crypto,
        Self::Voice,
        Self::Governance,
        Self::Social,
        Self::Call,
        Self::Notification,
        Self::Network,
        Self::System,
        Self::Transfer,
        Self::UnreadChanged,
        Self::Intent,
        Self::HeldReviews,
    ];
}

impl SubscriptionEvent {
    /// The category of this event.
    pub fn category(&self) -> EventCategory {
        match self {
            Self::ChannelMessage(_) => EventCategory::ChannelMessage,
            Self::Typing(_) => EventCategory::Typing,
            Self::Presence(_) => EventCategory::Presence,
            Self::Membership(_) => EventCategory::Membership,
            Self::Friend(_) => EventCategory::Friend,
            Self::GroupDm(_) => EventCategory::GroupDm,
            Self::Crypto(_) => EventCategory::Crypto,
            Self::Voice(_) => EventCategory::Voice,
            Self::Governance(_) => EventCategory::Governance,
            Self::Social(_) => EventCategory::Social,
            Self::Call(_) => EventCategory::Call,
            Self::Notification(_) => EventCategory::Notification,
            Self::Network(_) => EventCategory::Network,
            Self::System(_) => EventCategory::System,
            Self::Transfer(_) => EventCategory::Transfer,
            Self::UnreadChanged { .. } => EventCategory::UnreadChanged,
            Self::IntentPending { .. } => EventCategory::Intent,
            Self::HeldReviews(_) => EventCategory::HeldReviews,
        }
    }

    /// Extract the community anchor key from this event, if it has one.
    /// Returns None for global events (friend, network, unread).
    pub fn community(&self) -> Option<&str> {
        match self {
            Self::ChannelMessage(e) => match e {
                ChannelMessageEvent::New { community, .. }
                | ChannelMessageEvent::Edited { community, .. }
                | ChannelMessageEvent::Deleted { community, .. }
                | ChannelMessageEvent::ChannelSendStatus { community, .. }
                | ChannelMessageEvent::PostAdmissionChanged { community, .. }
                | ChannelMessageEvent::ChannelHistoryGap { community, .. }
                | ChannelMessageEvent::ChannelHistoryGapClosed { community, .. }
                | ChannelMessageEvent::AttachmentDownloaded { community, .. }
                | ChannelMessageEvent::ExpressionAssetReady { community, .. } => Some(community),
                // Direct-conversation events belong to a peer, not a
                // community.
                ChannelMessageEvent::DirectMessageReceived { .. }
                | ChannelMessageEvent::DirectMessageSent { .. }
                | ChannelMessageEvent::DmSendStatus { .. }
                | ChannelMessageEvent::DmHistoryGap { .. }
                | ChannelMessageEvent::DisappearingTimerChanged { .. }
                | ChannelMessageEvent::MessagesExpired { .. }
                | ChannelMessageEvent::ConversationFocusRequested { .. } => None,
            },
            Self::Typing(e) => match e {
                TypingEvent::Started { context, .. } | TypingEvent::Stopped { context, .. } => {
                    match context {
                        TypingContext::Channel { community, .. } => Some(community),
                        TypingContext::Dm { .. } | TypingContext::GroupDm { .. } => None,
                    }
                }
            },
            Self::Presence(e) => match e {
                PresenceEvent::CommunityMemberChanged { community, .. } => Some(community),
                // Neither is community-scoped: a DM peer's presence and
                // our own belong to the device, not to one community.
                PresenceEvent::FriendChanged { .. }
                | PresenceEvent::SelfChanged { .. }
                | PresenceEvent::SelfProfileChanged { .. } => None,
            },
            Self::Membership(e) => match e {
                // Device-scoped: it passes every community filter.
                MembershipEvent::Forgotten { .. } => None,
                MembershipEvent::JoinRequested { community, .. }
                | MembershipEvent::Joined { community, .. }
                | MembershipEvent::SelfJoined { community, .. }
                | MembershipEvent::JoinWithdrawn { community, .. }
                | MembershipEvent::MemberCardChanged { community, .. }
                | MembershipEvent::Left { community, .. }
                | MembershipEvent::Removed { community, .. }
                | MembershipEvent::Kicked { community, .. }
                | MembershipEvent::Banned { community, .. }
                | MembershipEvent::Unbanned { community, .. }
                | MembershipEvent::TimedOut { community, .. }
                | MembershipEvent::TimeoutRemoved { community, .. }
                | MembershipEvent::TimeoutStatusChanged { community, .. }
                | MembershipEvent::RolesChanged { community, .. }
                | MembershipEvent::OnboardingCompleted { community, .. }
                | MembershipEvent::OnboardingAnswersSubmitted { community, .. }
                | MembershipEvent::MembersRefreshed { community }
                | MembershipEvent::MemberDiscovered { community, .. }
                | MembershipEvent::JoinProgress { community, .. } => Some(community),
            },
            Self::Crypto(e) => match e {
                CryptoEvent::MekRotated { community, .. }
                | CryptoEvent::MekRequested { community, .. }
                | CryptoEvent::MekTransferred { community, .. } => Some(community),
                // Our prekey record is the identity's, not a community's.
                CryptoEvent::PrekeyRecordPublished { .. } => None,
            },
            // `None` for a DM call and for device changes, both of
            // which belong to no community.
            Self::Voice(e) => e.community(),
            Self::Governance(e) => Some(e.community()),
            Self::Social(e) => Some(match e {
                SocialEvent::ReactionAdded { community, .. }
                | SocialEvent::ReactionRemoved { community, .. }
                | SocialEvent::MessagePinned { community, .. }
                | SocialEvent::MessageUnpinned { community, .. }
                | SocialEvent::PollChanged { community, .. }
                | SocialEvent::ThreadCreated { community, .. }
                | SocialEvent::ThreadMessagePosted { community, .. }
                | SocialEvent::ThreadArchiveChanged { community, .. }
                | SocialEvent::EventCreated { community, .. }
                | SocialEvent::EventUpdated { community, .. }
                | SocialEvent::EventDeleted { community, .. }
                | SocialEvent::EventRsvpChanged { community, .. }
                | SocialEvent::EventReminder { community, .. }
                | SocialEvent::GameServerAdded { community, .. }
                | SocialEvent::GameServerRemoved { community, .. } => community,
            }),
            Self::System(e) => match e {
                SystemEvent::RaidDetected { community, .. }
                | SystemEvent::AutoModAlert { community, .. }
                | SystemEvent::BootstrapRequested { community, .. }
                | SystemEvent::BootstrapReceived { community } => Some(community),
                // Audit chain breakage is a local-device event, not community-scoped.
                SystemEvent::AuditChainBroken { .. }
                | SystemEvent::SkinChanged { .. }
                | SystemEvent::SkinTrialChanged { .. }
                | SystemEvent::SkinApplyFailed { .. }
                | SystemEvent::QuickWipeChanged { .. }
                | SystemEvent::ActivityAppended { .. }
                | SystemEvent::Infoview(_)
                | SystemEvent::FavouriteServerAdded { .. }
                | SystemEvent::ServersViewChanged { .. }
                | SystemEvent::SkinSignals { .. }
                | SystemEvent::SkinShell { .. } => None,
            },
            // Not community-scoped: a friend event, a network state
            // change and an unread bump all belong to the device, not
            // to one community.
            // A notification names its community inside the payload
            // where it has one, but the family as a whole is
            // device-scoped — a call and an app update belong to
            // no community.
            // A call belongs to its participants, not to a community.
            Self::Call(_)
            | Self::Network(_)
            | Self::Transfer(_)
            | Self::Notification(_)
            | Self::UnreadChanged { .. }
            | Self::IntentPending { .. }
            | Self::HeldReviews(_)
            | Self::Friend(_)
            | Self::GroupDm(_) => None,
        }
    }
}

/// Subscription filter for event routing.
///
/// Clients register filters to receive only events they care about.
/// Connections with zero filters receive zero events (fail closed).
/// Maximum 64 filters per connection to bound memory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubscriptionFilter {
    /// Event categories to match. None = all categories.
    pub categories: Option<Vec<EventCategory>>,
    /// Community scope (anchor key). None = all communities + global events.
    /// Some(key) = only events for that community + global events.
    pub community_scope: Option<String>,
    /// Match one local call.
    #[serde(default)]
    pub call_scope: Option<String>,
}

/// Maximum filters per connection.
pub const MAX_FILTERS_PER_CONNECTION: usize = 64;

impl SubscriptionFilter {
    /// Match all events.
    pub fn all() -> Self {
        Self {
            categories: None,
            community_scope: None,
            call_scope: None,
        }
    }

    /// Match all events for a specific community (plus global events).
    pub fn community(gov_key: String) -> Self {
        Self {
            categories: None,
            community_scope: Some(gov_key),
            call_scope: None,
        }
    }

    /// Match specific event categories across all communities.
    pub fn categories(cats: Vec<EventCategory>) -> Self {
        Self {
            categories: Some(cats),
            community_scope: None,
            call_scope: None,
        }
    }

    /// Match events from one call.
    pub fn call(call_id: String) -> Self {
        Self {
            categories: Some(vec![EventCategory::Call]),
            community_scope: None,
            call_scope: Some(call_id),
        }
    }

    /// Check if this filter matches an event.
    pub fn matches(&self, event: &SubscriptionEvent) -> bool {
        if let Some(id) = &self.call_scope {
            if !matches!(event, SubscriptionEvent::Call(call) if call.call_id() == Some(id.as_str()))
            {
                return false;
            }
        }
        // Category check
        if let Some(ref cats) = self.categories {
            if !cats.contains(&event.category()) {
                return false;
            }
        }

        // Community scope check
        if let Some(ref scope) = self.community_scope {
            // `if let` rather than `match`: only the Some arm acts.
            // Global events (friend, network, unread) have no community
            // and pass every community filter.
            if let Some(community) = event.community() {
                if community != scope {
                    return false;
                }
            }
        }

        true
    }
}
