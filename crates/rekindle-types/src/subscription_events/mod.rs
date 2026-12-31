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
mod workspace;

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
pub use typing::TypingEvent;
pub use voice::{
    JoinHandshake, LinkMeasurement, VoiceEvent, VoiceMediaReady, VoiceParticipant, VoiceScope,
};
pub use workspace::{ConversationRef, WorkspaceEvent};

use serde::{Deserialize, Serialize};

use crate::attention::Unread;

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
    /// What is unread in one place now: every count, not what was added.
    UnreadChanged(UnreadIn),
    /// Sessions and drafts, shared by every frontend of the identity.
    Workspace(WorkspaceEvent),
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
    /// The person answered the review held as `hold_id`: every other client
    /// of theirs drops it, and an automation that asked learns how it ended.
    IntentSettled {
        hold_id: crate::intent::IntentId,
        outcome: crate::intent::IntentOutcome,
    },
}

/// What unread counts belong to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnreadContext {
    Conversation(ConversationRef),
    /// Requests waiting for an answer. Each asks for us in person, so it
    /// counts as direct.
    FriendRequests,
}

/// What is unread in one place now, as `UnreadList` answers it and
/// [`SubscriptionEvent::UnreadChanged`] tells it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnreadIn {
    pub context: UnreadContext,
    pub unread: Unread,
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
    Workspace,
    Intent,
    /// A window's held-review snapshot (never journaled, so no filter
    /// ever matches it on a stream).
    HeldReviews,
    IntentSettled,
}

impl EventCategory {
    /// Every category, for subscribers that want all of them.
    pub const ALL: [Self; 20] = [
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
        Self::Workspace,
        Self::Intent,
        Self::HeldReviews,
        Self::IntentSettled,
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
            Self::Workspace(_) => EventCategory::Workspace,
            Self::IntentPending { .. } => EventCategory::Intent,
            Self::HeldReviews(_) => EventCategory::HeldReviews,
            Self::IntentSettled { .. } => EventCategory::IntentSettled,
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
            // An event of no community, such as a friend's, passes every
            // community filter.
            return event
                .scope()
                .community()
                .is_none_or(|community| community == scope);
        }

        true
    }
}
