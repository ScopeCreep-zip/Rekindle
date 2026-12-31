//! IPC protocol definitions: Request, Response, and Event enums.
//!
//! These are the typed payloads carried inside `Message<T>`. The bus server
//! routes based on the `Message` envelope; the payload is opaque to routing.
//!
//! Every `IpcRequest` variant maps 1:1 to a `rekindle_transport::operations::*`
//! function or a `QueryEngine` method. There are no catch-all variants — the
//! match in `daemon::dispatch` is exhaustive without a wildcard arm.
//!
//! A request that carries a secret (a passphrase, a proof, an archive)
//! writes its own `Debug`, in its domain's file, and prints [`REDACTED`]
//! there.

use serde::{Deserialize, Serialize};

/// What a request's `Debug` prints where a secret is.
const REDACTED: &str = "***REDACTED***";

// ── IPC Request ─────────────────────────────────────────────────────────

/// Frontend → Daemon request.
///
/// Every variant is explicitly matched in `daemon::dispatch::dispatch()`.
/// No wildcard arm — adding a variant here forces a handler implementation.
///
/// Variant naming: `{Domain}{Verb}` — e.g., `ChannelCreate`, `FriendRemove`.
/// This convention makes the exhaustive match self-documenting.
#[derive(Clone, Serialize, Deserialize)]
pub enum IpcRequest {
    // ── Identities and the node ────────────────────────────────────
    /// The identities on this device: creating one, listing them, unlocking
    /// one and locking it, its public data, its archive, rotating its key
    /// and deleting it.
    Identity(IdentityRequest),
    /// An identity's factors besides its passphrase: what an SSH key signs to
    /// open it, and the SSH keys that do.
    Factor(FactorRequest),
    /// What the node serves of itself: its status, stopping it, and the
    /// factory reset.
    Node(NodeRequest),
    /// The quick wipe: arming it with a duress passphrase and a panic
    /// shortcut, disarming it, and the shortcut's trigger.
    QuickWipe(QuickWipeRequest),

    // ── Friends (plans E2.1, E2.3) ────────────────────────────────
    /// Requests and invites, the buddy list and its groups, blocking,
    /// session resets, a friend's identity rotation, and whether we
    /// verified their key.
    Friend(FriendRequest),

    // ── Communities (plan E3.1) ──────────────────────────────────
    /// A community-domain request: communities, channels, categories,
    /// roles, moderation, invites, game servers and channel keys.
    Community(CommunityRequest),

    // ── File transfers (plan E7.2 G12) ─────────────────────────────
    /// The Downloads view: list, start (resume), stop, open (reveal), remove.
    Transfer(TransferRequest),

    // ── DMs ───────────────────────────────────────────────────────
    /// Direct messages with one friend: sending, the typing report, the
    /// inbox and a conversation's history.
    Dm(DmRequest),
    /// What was read of a channel, a thread, a DM or a group.
    Reading(ReadingRequest),
    /// The threads the user follows.
    Following(FollowingRequest),
    /// The unsent text of a conversation.
    Draft(DraftRequest),
    /// The user's sessions: what is open, and where the terminals place it.
    Workspace(WorkspaceRequest),
    /// What the user does with a send that failed (plan E2.5): retry it, or
    /// discard it.
    Outbox(OutboxRequest),

    // ── Group DMs (plan E2.6) ──────────────────────────────────────
    /// Create, answer, rename, invite into, send to, read and leave a
    /// group DM.
    GroupDm(GroupDmRequest),
    /// A group DM's game lobby (plan E7.2 G6): host, join, leave, close,
    /// launch and the lobby the group shows.
    Lobby(LobbyRequest),
    /// The disappearing-message timer of a DM or a group DM (plan E7.1).
    Disappearing(DisappearingRequest),

    // ── Intents (plan D3.3, ADR 0019) ──────────────────────────────
    /// Commit a held action with the proof its review asked for.
    IntentCommit {
        intent_id: rekindle_types::intent::IntentId,
        proof: rekindle_types::intent::IntentProof,
    },
    /// Drop a held action.
    IntentCancel {
        intent_id: rekindle_types::intent::IntentId,
    },
    /// Take back an action that ran, while its offer lasts (plan E1.1):
    /// the inverse the host stored goes through the gate as a request of
    /// its own.
    Undo {
        id: rekindle_types::intent::IntentId,
    },

    // ── Subscriptions ─────────────────────────────────────────────
    /// Subscribe to events matching filters. `from` is the last cursor this
    /// client processed (plan D3.2): what followed it is replayed, then
    /// `Resumed`, or `InvalidSession` when the host can no longer serve it.
    /// `None` subscribes to live events only.
    Subscribe {
        filters: Vec<SubscriptionFilter>,
        from: Option<rekindle_types::subscription_events::Cursor>,
    },
    /// Unsubscribe from events matching filters.
    Unsubscribe { filters: Vec<SubscriptionFilter> },

    // ── What is this identity's own (plans E1.1, E7.2) ────────────
    /// Our own presence: the status we pick, our status message, and a game
    /// set by hand.
    Presence(PresenceRequest),
    /// The name, the bio and the picture: ours, and what a friend's shows.
    Profile(ProfileRequest),
    /// The preferences the Host acts on.
    Preferences(PreferencesRequest),
    /// Time played, the hide list, launching a game and inviting to one.
    Game(GameRequest),
    /// The Servers view (plan E7.2 G3): the view, forgetting a visit, and
    /// our favourite servers.
    Servers(ServersRequest),
    /// Skins (plan E7.7.2): the library, the identity's and the device's
    /// choice, what a window applies, the editor's drafts, and the actions a
    /// skin's nodes run.
    Skin(SkinRequest),

    // ── Voice ─────────────────────────────────────────────────────
    /// Our own voice session: joining, leaving, what we are in, and our own
    /// mute and deafen.
    Voice(VoiceRequest),

    // ── The Host itself ───────────────────────────────────────────
    /// The activity feed, Infoviews, the local search, the audit log, links,
    /// the network, this device's prekeys, the agents and their policy.
    Host(HostRequest),

    #[cfg(all(feature = "webdriver-test", debug_assertions))]
    WebdriverPostSkippingLocalPermission {
        channel: String,
        body: String,
        reply_to: Option<String>,
    },
    #[cfg(all(feature = "webdriver-test", debug_assertions))]
    WebdriverHoldGovernanceOps { community: String },
    #[cfg(all(feature = "webdriver-test", debug_assertions))]
    WebdriverReleaseGovernanceOps { community: String },

    /// Verified held-group calls.
    GroupCall(GroupCallRequest),
}

mod capability;
pub mod community;
mod debug;
pub mod disappearing;
pub mod dm;
mod domains;
pub mod drafts;
pub mod factor;
pub mod following;
pub mod friend;
pub mod game;
pub mod group_calls;
pub mod group_dm;
pub mod host;
pub mod identity;
mod lane;
pub mod lobby;
pub mod node;
pub mod outbox;
pub mod preferences;
pub mod presence;
pub mod profile;
pub mod quick_wipe;
pub mod reading;
mod request;
mod response;
pub mod servers;
pub mod skin;
pub mod transfer;
#[cfg(test)]
mod variant_names;
pub mod voice;
pub mod workspace;

mod exports;
pub use exports::*;
