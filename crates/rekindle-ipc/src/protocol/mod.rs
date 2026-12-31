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

use super::message::AgentType;
use rekindle_types::preferences::MediaDeviceChoice;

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

    // ── Local search (plan E7.2 G11) ───────────────────────────────
    /// Search what we already hold, scoped by the view it was opened from
    /// (SK2-G §8): friends, groups and members we know; our servers; our
    /// held files; or one direct conversation's messages. Answered from
    /// the database only (`dto::local_search::LocalSearchResult`).
    LocalSearch {
        #[serde(with = "rekindle_types::wire_json")]
        scope: rekindle_types::dto::local_search::LocalSearchScope,
        query: String,
    },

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

    // ── Prekeys ─────────────────────────────────────────────────
    /// This device's prekey record and its upkeep (plan E2.4):
    /// `dto::identity::PrekeyStatus`.
    PrekeyStatus,

    // ── Presence and profile (plan E1.1) ──────────────────────────
    /// Set our status. `Offline` is refused: only the host's teardown
    /// writes it; "Appear Offline" is `Invisible`, which peers cannot tell
    /// from it.
    PresenceSet {
        status: rekindle_types::presence::SessionStatus,
    },
    /// Set our status message (`MAX_STATUS_LEN`).
    PresenceSetMessage { message: String },
    /// Our own status, message, game and idle state
    /// (`dto::presence::OwnPresenceView`).
    PresenceGet,
    /// Our time in each detected game and when we last played it, the
    /// most recent first (`Vec<dto::presence::GameTotalView>`, plan E7.2).
    GameTotalsGet,
    /// A friend's time in each game, as they last shared it (plan E7.2:
    /// `friend_game_totals`, `Vec<dto::presence::GameTotalView>`, empty
    /// when they share none).
    FriendGameTotalsGet { public_key: String },
    /// Our bio (plan E7.2: `identity.bio`, `Option<String>`).
    ProfileBioGet,
    /// A friend's bio as their last `ProfileBio` stated it (plan E7.2:
    /// `friends.bio`, `Option<String>`).
    FriendBioGet { public_key: String },
    /// Change our bio (plan E7.2): blank removes it; 190 characters at most.
    /// It goes to every accepted friend as a ratchet-sealed `ProfileBio`,
    /// never in the profile record. The bio as stored comes back.
    ProfileSetBio { bio: String },
    /// Change the name we show: the identity's database, the registry and
    /// profile subkey 0.
    ProfileSetNickname { display_name: String },
    /// Turn DM read receipts on or off (plan E2.5, r10): the identity's
    /// `Preferences.read_receipts_enabled`; the preferences come back.
    SetReadReceiptsEnabled { enabled: bool },
    /// Share our game totals with friends, or stop (plan E7.2): the
    /// identity's `Preferences.share_game_totals`; turning it on sends them
    /// to every accepted friend. The preferences come back.
    SetShareGameTotals { enabled: bool },
    /// Scan for games or stop (plan E7.2): the identity's
    /// `Preferences.game_detection_enabled`, local only. Off, no process is
    /// scanned; the change takes effect at once. The preferences come back.
    SetGameDetection { enabled: bool },
    /// Auto-away's idle threshold, minutes, 0 off (plan E7.4): the
    /// identity's `Preferences.auto_away_minutes`, local only, applied at
    /// once: an auto-away whose reason went (off, or a threshold above our
    /// idle time) restores the status it replaced; a status the user picked
    /// stays. The preferences come back.
    SetAutoAway { minutes: u32 },
    /// Show friends the game we play, or stop (plan E7.2): the identity's
    /// `Preferences.share_current_game`, split from detection, off by
    /// default; a hidden game is never shown. The preferences come back.
    SetShareCurrentGame { enabled: bool },
    /// Keep the local activity feed or stop (plan E7.15, Infoview design
    /// §3.3): the identity's `Preferences.keep_activity_log`, on by
    /// default, local only. Off clears the feed and no entry is written
    /// until it is turned on again. The preferences come back.
    SetKeepActivityLog { enabled: bool },
    /// The activity feed, newest first (plan E7.15, the Infoview's "View
    /// More"): up to `limit` (1–100) entries after row `before` in that
    /// order (`Vec<activity::ActivityListItem>`), each friend's names as
    /// the Host holds them now.
    ActivityList { before: Option<i64>, limit: u16 },
    /// A subject's Infoview (plan E7.15, IV4; design §2.2:
    /// `dto::infoview::InfoviewView`), composed by the Host from what this
    /// identity already holds. `window` now shows `subject`, and the Host
    /// pushes its view again as it changes (`InfoviewEvent::Updated`, to
    /// that window only). The desktop shell fills `window` from the calling
    /// webview's own label, never from the page (lead decision (48)); the
    /// CLI and TUI send their fixed labels.
    InfoviewGet {
        #[serde(with = "rekindle_types::wire_json")]
        subject: crate::protocol::InfoviewSubject,
        window: String,
    },
    /// The games on the hide list (plan E7.2,
    /// `Vec<dto::presence::HiddenGameView>`).
    HiddenGamesGet,
    /// Hide a game from everyone (plan E7.2): never our shown game, never in
    /// the totals friends receive; still recorded locally. The hide list
    /// comes back.
    GameHide { game_id: u32 },
    /// Take a game off the hide list (plan E7.2). The hide list comes back.
    GameUnhide { game_id: u32 },
    /// The games we can launch (plan E7.15 IV3,
    /// `Vec<dto::presence::InstalledGameView>`): the bundled database's
    /// games Steam has installed (read only while game detection is on),
    /// with the games we have played, minus the hide list.
    InstalledGamesGet,
    /// Launch a game, to `server` when given (lead decision (50)): the one
    /// launch path for every frontend. `source` says where the address came
    /// from and so the intent class: a peer's address is TrustChanging, the
    /// review naming it; our own favourite or an installed game is Routine.
    /// `Installed` takes no server, every other source one.
    GameLaunch {
        game_id: u32,
        server: Option<rekindle_types::game_server::ServerAddress>,
        source: rekindle_types::game_server::JoinSource,
    },
    /// The Servers view (plan E7.2 G3): the view, forgetting a visit, and
    /// our favourite servers.
    Servers(ServersRequest),
    /// Invite an accepted friend to join us on a game server (plan E7.2): a
    /// ratchet-sealed `GameInvite` (0x0170) through the outbox. `server`
    /// is parsed on decode, so no unparsed address enters. Refused for a
    /// hidden game and while `share_current_game` is off. The outbox id.
    GameInviteSend {
        public_key: String,
        game_id: u32,
        server: rekindle_types::game_server::ServerAddress,
    },
    /// Change our avatar: the image, of the kind its sender declares (the
    /// file picker's MIME type, the file's extension), is decoded by
    /// `rekindle-image` as that kind only, made a 128 px WebP, saved and
    /// published to profile subkey 3.
    ProfileSetAvatar {
        image: Vec<u8>,
        kind: rekindle_types::image_kind::ImageKind,
    },
    /// Our own or a friend's avatar (WebP bytes), from the database.
    AvatarGet { public_key: String },
    /// Skins (plan E7.7.2): the library, the identity's and the device's
    /// choice, what a window applies, the editor's drafts, and the actions a
    /// skin's nodes run.
    Skin(SkinRequest),
    /// Set game presence info.
    GamePresenceSet {
        game_name: String,
        game_id: Option<u32>,
        elapsed_seconds: u32,
        server_address: Option<String>,
    },
    /// Clear game presence.
    GamePresenceClear,

    // ── Audit (plan E1.1) ─────────────────────────────────────────
    /// Verify the identity's tamper-evident log end to end
    /// (`dto::audit::AuditVerified`).
    AuditVerify,
    /// Write the log's entries after `since` (`dto::audit::AuditEntryView`)
    /// as JSON to the absolute `path` the frontend picked
    /// (`dto::audit::AuditExported`). Protected: the user reviews it first.
    AuditExport { since: u64, path: String },

    // ── Links (plan E1.1) ─────────────────────────────────────────
    /// Open an https link in the system browser: reviewed as
    /// `OpenExternalUrl` (the IP address leaves), answered with the
    /// normalized URL, which the shell opens.
    LinkOpen { url: String },

    // ── Voice ─────────────────────────────────────────────────────
    /// Join a voice channel.
    VoiceJoin {
        community: String,
        channel: String,
        muted: bool,
        deafened: bool,
    },
    /// Leave the current voice session.
    VoiceLeave,

    // ── Network / Node ────────────────────────────────────────────
    /// Get detailed network status (peers, routes, circuits).
    NetworkStatus,
    /// Get peer snapshot for display.
    NetworkPeers,

    // ── Agent Management ──────────────────────────────────────────
    /// Authorize a separate agent key with reviewed, declared capabilities.
    AgentRegister {
        public_key: String,
        name: String,
        agent_type: AgentType,
        capabilities: Vec<String>,
    },
    /// Revoke an agent's registration.
    AgentRevoke { name: String },
    /// Reload authorization policy from disk.
    PolicyReload,

    /// The static role-editor permission catalogue, available in any state.
    PermissionCatalogue,

    /// This unlocked identity's current backend-held reviews (plan S7d-keys.10).
    IntentListHeld,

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

    /// Read the saved media device selections.
    MediaDevicesGet,
    /// Set one local capture or playback preference.
    SetMediaDevice { choice: MediaDeviceChoice },
    /// Verified held-group calls.
    GroupCall(GroupCallRequest),
}

mod capability;
mod community;
mod debug;
pub mod disappearing;
pub mod dm;
mod drafts;
pub mod factor;
mod following;
pub mod friend;
mod group_calls;
pub mod group_dm;
pub mod identity;
mod lane;
pub mod lobby;
pub mod node;
pub mod outbox;
pub mod quick_wipe;
mod reading;
mod request;
mod response;
mod servers;
pub mod skin;
mod transfer;
#[cfg(test)]
mod variant_names;
mod workspace;

mod exports;
pub use exports::*;
