//! Unsent text, carried as `IpcRequest::Draft`. A conversation has one draft,
//! which every terminal and window shares.

use rekindle_types::draft::Draft;
use rekindle_types::subscription_events::ConversationRef;
use serde::{Deserialize, Serialize};

use crate::message::SecurityLevel;
use crate::protocol::Lane;

/// A request about drafts.
#[derive(Clone, Serialize, Deserialize)]
pub enum DraftRequest {
    /// The conversations that have a draft, the last saved first
    /// (`Vec<ConversationRef>`).
    #[serde(rename = "DraftList")]
    List,
    /// The draft of a conversation (`StoredDraft`), an empty one at revision 0
    /// when nothing was ever typed there.
    #[serde(rename = "DraftGet")]
    Get { conversation: ConversationRef },
    /// Store a draft made from the copy at revision `from`; an empty one
    /// clears it (`DraftSaved`). It is sent by the conversation's own send
    /// request, which names its revision.
    #[serde(rename = "DraftSave")]
    Save {
        conversation: ConversationRef,
        from: u64,
        draft: Draft,
    },
}

impl DraftRequest {
    pub(crate) fn class(&self) -> (&'static str, Lane, SecurityLevel) {
        let (name, lane) = match self {
            Self::List => ("DraftList", Lane::Query),
            Self::Get { .. } => ("DraftGet", Lane::Query),
            Self::Save { .. } => ("DraftSave", Lane::Write),
        };
        (name, lane, SecurityLevel::Authenticated)
    }
}

/// Never the text, nor whom it is to.
impl std::fmt::Debug for DraftRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct(self.class().0);
        if let Self::Save { from, draft, .. } = self {
            shown.field("from", from).field("draft", draft);
        }
        shown.finish_non_exhaustive()
    }
}
