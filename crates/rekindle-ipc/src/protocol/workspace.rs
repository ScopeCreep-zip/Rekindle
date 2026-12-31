//! The user's sessions, carried as `IpcRequest::Workspace`. The Host holds
//! them; a terminal shows one and asks for changes to it. Which client asks
//! is known from its connection, never from what it says.
//!
//! Every id and name is checked as it is decoded. What is on the user's
//! screen is nobody else's, so no agent asks.

use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::layout::PaneId;
use rekindle_workspace::session::{Revision, SessionId, SessionName};
use rekindle_workspace::workspace::{Change as WorkspaceChange, Workspace};
use serde::{Deserialize, Serialize};

use super::request::{domain, request};

/// A session in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEntry {
    pub id: SessionId,
    pub name: SessionName,
    pub revision: Revision,
    /// It was deleted and can still be opened again.
    pub deleted: bool,
    /// The conversations its panes show, each once: what its badge counts.
    pub shows: Vec<ConversationRef>,
}

/// The answer to [`Change`]. The event for the same revision is this
/// client's own change coming back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeAnswer {
    pub workspace: Workspace,
    /// The panes the change opened, in order.
    pub opened: Vec<PaneId>,
}

request! {
    /// Every session, oldest first, the deleted ones that can still be
    /// opened again among them.
    #[derive(Debug)]
    List,
    "WorkspaceList", Query, Authenticated, None => Vec<SessionEntry>
}

request! {
    /// Make a session with only its home tab.
    #[derive(Debug)]
    Create { name: SessionName },
    "WorkspaceCreate", Write, Authenticated, None => SessionEntry
}

request! {
    /// The session as it is now: on attaching, and after a missed revision.
    #[derive(Debug)]
    Get { session: SessionId },
    "WorkspaceGet", Query, Authenticated, None => Workspace
}

request! {
    /// Change what is open or where it is placed.
    #[derive(Debug)]
    Change { session: SessionId, change: WorkspaceChange },
    "WorkspaceChange", Write, Authenticated, None => ChangeAnswer
}

request! {
    /// Delete a session. It can be opened again for a while.
    #[derive(Debug)]
    Delete { session: SessionId },
    "WorkspaceDelete", Write, Authenticated, None => ()
}

request! {
    /// Open a deleted session again.
    #[derive(Debug)]
    Reopen { session: SessionId },
    "WorkspaceReopen", Write, Authenticated, None => SessionEntry
}

domain! {
    /// A request about sessions. The order is the wire: a request is added
    /// at the end.
    WorkspaceRequest in Workspace {
        List,
        Create,
        Get,
        Change,
        Delete,
        Reopen,
    }
}
