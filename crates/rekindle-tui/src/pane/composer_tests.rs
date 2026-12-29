use rekindle_client::ClientError;
use rekindle_types::subscription_events::ConversationRef;
use serde_json::json;

use super::{Asked, Composers, Wanted};

fn asked(wanted: &[Wanted]) -> Vec<Asked> {
    wanted
        .iter()
        .filter_map(|wanted| match wanted {
            Wanted::Ask(ask) => Some(ask.asked),
            Wanted::Explain(_) => None,
        })
        .collect()
}

/// A composer of a DM whose stored draft was read, and is empty.
fn opened() -> (Composers, ConversationRef) {
    let of = ConversationRef::dm(&"a".repeat(64));
    let mut composers = Composers::default();
    assert_eq!(asked(&composers.show(&of)), [Asked::Read]);
    let empty = json!({ "draft": { "text": "", "caret": 0, "replyTo": null }, "revision": 0 });
    composers.answered(&of, Asked::Read, Ok(empty));
    (composers, of)
}

#[test]
fn what_is_typed_is_saved_then_sent_and_stays_until_the_host_took_it() {
    let (mut composers, of) = opened();
    assert_eq!(asked(&composers.insert(&of, "hello")), [Asked::Save]);
    assert_eq!(asked(&composers.send(&of)), [], "the save is still out");
    let sending = composers.answered(&of, Asked::Save, Ok(json!({ "at": 1 })));
    assert_eq!(asked(&sending), [Asked::Send]);
    let refused = ClientError::Daemon {
        code: 429,
        message: "Slow mode".into(),
        remediation: None,
    };
    composers.answered(&of, Asked::Send, Err(refused));
    assert_eq!(composers.text(&of).expect("open").text, "hello");
}

#[test]
fn an_answer_lost_with_the_link_is_settled_by_the_draft() {
    let (mut composers, of) = opened();
    composers.insert(&of, "hello");
    let lost = ClientError::ConnectionLost {
        request: "DraftSave",
    };
    assert_eq!(asked(&composers.answered(&of, Asked::Save, Err(lost))), []);
    assert_eq!(asked(&composers.attached()), [Asked::Read]);
    assert_eq!(composers.text(&of).expect("open").text, "hello");
}
