use rekindle_types::draft::Draft;
use rekindle_types::subscription_events::ConversationRef;

use super::*;

fn save(text: &str, caret: u32) -> Checked {
    check(&DraftRequest::from(drafts::Save {
        conversation: ConversationRef::group(&"ab".repeat(16)),
        from: 0,
        draft: Draft {
            text: text.into(),
            caret,
            reply_to: None,
        },
    }))
}

#[test]
fn text_too_long_to_send_is_still_kept() {
    let long = "é".repeat(rekindle_types::key_format::MAX_MESSAGE_LEN + 1);
    assert!(save(&long, 0).is_ok());
    assert!(save(&"é".repeat(MAX_DRAFT + 1), 0).is_err());
}

#[test]
fn the_caret_counts_characters_not_bytes() {
    assert!(save("éé", 2).is_ok());
    assert!(save("éé", 3).is_err());
}
