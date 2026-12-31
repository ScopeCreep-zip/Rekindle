//! Unsent text, carried as `IpcRequest::Draft`. A conversation has one draft,
//! which every terminal and window shares.
//!
//! What the user typed and did not send is nobody else's: no agent reads or
//! writes it, and no log holds it or whom it is to.

use rekindle_types::draft::{Draft, DraftSaved, StoredDraft};
use rekindle_types::subscription_events::ConversationRef;

use super::request::{domain, request};

request! {
    /// The conversations that have a draft, the last saved first.
    #[derive(Debug)]
    List,
    "DraftList", Query, Authenticated, None => Vec<ConversationRef>
}

request! {
    /// The draft of a conversation, an empty one at revision 0 when nothing
    /// was ever typed there.
    Get { conversation: ConversationRef },
    "DraftGet", Query, Authenticated, None => StoredDraft
}

impl std::fmt::Debug for Get {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Get").finish_non_exhaustive()
    }
}

request! {
    /// Store a draft made from the copy at revision `from`; an empty one
    /// clears it. It is sent by the conversation's own send request, which
    /// names its revision.
    Save { conversation: ConversationRef, from: u64, draft: Draft },
    "DraftSave", Write, Authenticated, None => DraftSaved
}

/// `Draft`'s own `Debug` shows no text.
impl std::fmt::Debug for Save {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Save")
            .field("from", &self.from)
            .field("draft", &self.draft)
            .finish_non_exhaustive()
    }
}

domain! {
    /// A request about drafts. The order is the wire: a request is added at
    /// the end.
    DraftRequest in Draft {
        List,
        Get,
        Save,
    }
}
