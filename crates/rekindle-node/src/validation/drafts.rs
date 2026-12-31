//! The fields of a draft request.

use rekindle_ipc::protocol::{drafts, DraftRequest, Refusal};

use super::reading::conversation;
use super::rich_messaging::message_id;
use super::{opt, Checked};

/// The longest draft, in characters: far past the longest message, so a paste
/// that is too long to send is kept until the user shortens it.
const MAX_DRAFT: usize = 65_536;

pub(super) fn check(request: &DraftRequest) -> Checked {
    match request {
        DraftRequest::List(_) => Ok(()),
        DraftRequest::Get(drafts::Get { conversation: c }) => conversation(c),
        DraftRequest::Save(drafts::Save {
            conversation: c,
            from: _,
            draft,
        }) => {
            conversation(c)?;
            opt(draft.reply_to.as_deref(), message_id)?;
            // No character is refused here: that would lose typed text. The
            // send checks them.
            let length = draft.text.chars().count();
            if length > MAX_DRAFT {
                return Err(Refusal::new(
                    400,
                    format!("a draft holds at most {MAX_DRAFT} characters, got {length}"),
                ));
            }
            if usize::try_from(draft.caret).map_or(true, |caret| caret > length) {
                return Err(Refusal::new(400, "the caret is past the draft's end"));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "drafts_tests.rs"]
mod tests;
