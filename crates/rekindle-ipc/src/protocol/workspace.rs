//! The user's sessions, carried as `IpcRequest::Workspace`. The Host holds
//! them; a terminal shows one and asks for changes to it. Which client asks
//! is known from its connection, never from what it says.

use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::layout::PaneId;
use rekindle_workspace::session::{Revision, SessionId, SessionName};
use rekindle_workspace::workspace::{Change, Workspace};
use serde::{Deserialize, Serialize};

use crate::message::SecurityLevel;
use crate::protocol::Lane;

/// A request about sessions. Every id and name is checked as it is decoded.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum WorkspaceRequest {
    /// Every session, oldest first, the deleted ones that can still be
    /// opened again among them (`Vec<SessionEntry>`).
    #[serde(rename = "WorkspaceList")]
    List,
    /// Make a session with only its home tab (`SessionEntry`).
    #[serde(rename = "WorkspaceCreate")]
    Create { name: SessionName },
    /// The session as it is now (`Workspace`): on attaching, and after a
    /// missed revision.
    #[serde(rename = "WorkspaceGet")]
    Get { session: SessionId },
    /// Change what is open or where it is placed (`ChangeAnswer`).
    #[serde(rename = "WorkspaceChange")]
    Change { session: SessionId, change: Change },
    /// Delete a session. It can be opened again for a while.
    #[serde(rename = "WorkspaceDelete")]
    Delete { session: SessionId },
    /// Open a deleted session again (`SessionEntry`).
    #[serde(rename = "WorkspaceReopen")]
    Reopen { session: SessionId },
}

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

/// The answer to `WorkspaceChange`. The event for the same revision is this
/// client's own change coming back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeAnswer {
    pub workspace: Workspace,
    /// The panes the change opened, in order.
    pub opened: Vec<PaneId>,
}

impl WorkspaceRequest {
    pub(crate) fn class(&self) -> (&'static str, Lane, SecurityLevel) {
        let (name, lane) = match self {
            Self::List => ("WorkspaceList", Lane::Query),
            Self::Create { .. } => ("WorkspaceCreate", Lane::Write),
            Self::Get { .. } => ("WorkspaceGet", Lane::Query),
            Self::Change { .. } => ("WorkspaceChange", Lane::Write),
            Self::Delete { .. } => ("WorkspaceDelete", Lane::Write),
            Self::Reopen { .. } => ("WorkspaceReopen", Lane::Write),
        };
        (name, lane, SecurityLevel::Authenticated)
    }
}
