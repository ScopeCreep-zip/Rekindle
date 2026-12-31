//! What the Host answers of itself and of all it holds: the activity feed,
//! Infoviews, the local search, the audit log, links, the network, this
//! device's prekeys, the agents and their policy.

use rekindle_types::activity::ActivityListItem;
use rekindle_types::display::{NetworkState, PeerSnapshot};
use rekindle_types::dto::audit::{AuditExported, AuditVerified};
use rekindle_types::dto::infoview::{InfoviewSubject, InfoviewView};
use rekindle_types::dto::local_search::{LocalSearchResult, LocalSearchScope};

use super::request::{domain, redacted, request};
use super::AgentCapability;
use crate::message::AgentType;

request! {
    /// Search what we already hold, scoped by the view it was opened from
    /// (plan E7.2 G11, SK2-G §8): friends, groups and members we know; our
    /// servers; our held files; or one direct conversation's messages. No
    /// agent may: one search reads more than any one read capability grants.
    LocalSearch {
        #[serde(with = "rekindle_types::wire_json")]
        scope: LocalSearchScope,
        query: String,
    },
    "LocalSearch", Query, Authenticated, None => LocalSearchResult
}

request! {
    /// This device's prekey record and its upkeep (plan E2.4).
    #[derive(Debug)]
    PrekeyStatus,
    "PrekeyStatus", Query, Authenticated, None => rekindle_types::dto::identity::PrekeyStatus
}

request! {
    /// The activity feed, newest first (plan E7.15, the Infoview's "View
    /// More"): up to `limit` (1–100) entries after row `before` in that
    /// order, each friend's names as the Host holds them now.
    #[derive(Debug)]
    ActivityList { before: Option<i64>, limit: u16 },
    "ActivityList", Query, Authenticated, Some(AgentCapability::FriendsRead)
        => Vec<ActivityListItem>
}

/// What an agent needs to see `subject`'s Infoview: its own domain decides.
/// `Selection` follows a local window and can move between domains, so no
/// agent may ask it.
const fn to_see(subject: &InfoviewSubject) -> Option<AgentCapability> {
    match subject {
        InfoviewSubject::Community { .. } => Some(AgentCapability::CommunitiesRead),
        InfoviewSubject::GroupDm { .. } => Some(AgentCapability::ImHistory),
        InfoviewSubject::Selection => None,
        InfoviewSubject::Own
        | InfoviewSubject::Friend { .. }
        | InfoviewSubject::FriendGroup { .. } => Some(AgentCapability::FriendsRead),
    }
}

request! {
    /// A subject's Infoview (plan E7.15, IV4; design §2.2), composed by the
    /// Host from what this identity already holds. `window` now shows
    /// `subject`, and the Host pushes its view again as it changes
    /// (`InfoviewEvent::Updated`, to that window only). The desktop shell
    /// fills `window` from the calling webview's own label, never from the
    /// page (lead decision (48)); the CLI and TUI send their fixed labels.
    #[derive(Debug)]
    InfoviewGet {
        #[serde(with = "rekindle_types::wire_json")]
        subject: InfoviewSubject,
        window: String,
    },
    "InfoviewGet", Query, Authenticated, Some(AgentCapability::FriendsRead) => InfoviewView,
    |asked| to_see(&asked.subject)
}

request! {
    /// Verify the identity's tamper-evident log end to end. The log is the
    /// user's own, never an agent's.
    #[derive(Debug)]
    AuditVerify,
    "AuditVerify", Query, Authenticated, None => AuditVerified
}

request! {
    /// Write the log's entries after `since` as JSON to the absolute `path`
    /// the frontend picked. Protected: the user reviews it first.
    AuditExport { since: u64, path: String },
    "AuditExport", Query, Authenticated, None => AuditExported
}

request! {
    /// Open an https link in the system browser: reviewed as
    /// `OpenExternalUrl` (the IP address leaves), answered with the
    /// normalized URL, which the shell opens. The user's own browser, never
    /// an agent's.
    LinkOpen { url: String },
    "LinkOpen", Query, Authenticated, None => String
}

request! {
    /// How the node stands on the network: its attachment, peers, route and
    /// circuits.
    #[derive(Debug)]
    NetworkStatus,
    "NetworkStatus", Query, Authenticated, Some(AgentCapability::NetworkRead) => NetworkState
}

request! {
    /// The peers we know, for display.
    #[derive(Debug)]
    NetworkPeers,
    "NetworkPeers", Query, Authenticated, Some(AgentCapability::NetworkRead) => Vec<PeerSnapshot>
}

request! {
    /// Authorize a separate agent key with reviewed, declared capabilities.
    AgentRegister {
        public_key: String,
        name: String,
        agent_type: AgentType,
        capabilities: Vec<String>,
    },
    "AgentRegister", Write, Admin, None => ()
}

request! {
    /// Revoke an agent's registration.
    AgentRevoke { name: String },
    "AgentRevoke", Write, Admin, None => ()
}

request! {
    /// Reload the authorization policy from disk.
    #[derive(Debug)]
    PolicyReload,
    "PolicyReload", Write, Admin, None => ()
}

request! {
    /// The static role-editor permission catalogue, in any state.
    #[derive(Debug)]
    PermissionCatalogue,
    "PermissionCatalogue", Query, Open, None
        => rekindle_types::dto::permission_catalogue::PermissionCatalogue
}

request! {
    /// The reviews the Host holds for this identity (plan S7d-keys.10).
    #[derive(Debug)]
    IntentListHeld,
    "IntentListHeld", Query, Authenticated, None => Vec<rekindle_types::intent::HeldReview>
}

// What the user searched for, a path that names the OS user, a URL that may
// carry a token, and what the user calls an agent.
redacted!(
    LocalSearch { scope; query },
    AuditExport { since; path },
    LinkOpen { ; url },
    AgentRegister { agent_type, capabilities; name },
    AgentRevoke { ; name },
);

domain! {
    /// A request about the Host itself, or about all it holds.
    HostRequest in Host {
        LocalSearch,
        PrekeyStatus,
        ActivityList,
        InfoviewGet,
        AuditVerify,
        AuditExport,
        LinkOpen,
        NetworkStatus,
        NetworkPeers,
        AgentRegister,
        AgentRevoke,
        PolicyReload,
        PermissionCatalogue,
        IntentListHeld,
    }
}
