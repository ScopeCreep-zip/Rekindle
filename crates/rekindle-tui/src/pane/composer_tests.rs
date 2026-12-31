use rekindle_client::{ClientError, Ran};
use rekindle_types::subscription_events::ConversationRef;
use serde_json::json;

use super::{Asked, Composers, Wanted};

/// A request the Host took and answered with `data`.
fn ran(data: serde_json::Value) -> Ran {
    Ran {
        data,
        reversibility: None,
        undo: None,
    }
}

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
    composers.answered(&of, Asked::Read, Ok(ran(empty)));
    (composers, of)
}

#[test]
fn what_is_typed_is_saved_then_sent_and_stays_until_the_host_took_it() {
    let (mut composers, of) = opened();
    assert_eq!(asked(&composers.insert(&of, "hello")), [Asked::Save]);
    assert_eq!(asked(&composers.send(&of)), [], "the save is still out");
    let sending = composers.answered(&of, Asked::Save, Ok(ran(json!({ "at": 1 }))));
    assert_eq!(asked(&sending), [Asked::Send]);
    let refused = ClientError::Daemon {
        code: 429,
        message: "Slow mode".into(),
        remediation: None,
    };
    composers.answered(&of, Asked::Send, Err(refused));
    assert_eq!(composers.text(&of).expect("open").text, "hello");
}

/// Type `text` and send it, the Host taking each step.
fn sent(composers: &mut Composers, of: &ConversationRef, text: &str, at: u64) {
    composers.insert(of, text);
    composers.send(of);
    composers.answered(of, Asked::Save, Ok(ran(json!({ "at": at }))));
    composers.answered(of, Asked::Send, Ok(ran(json!({}))));
}

fn text(composers: &Composers, of: &ConversationRef) -> String {
    composers.text(of).expect("open").text.clone()
}

#[test]
fn what_was_sent_is_recalled_and_what_was_being_written_comes_back() {
    let (mut composers, of) = opened();
    let nothing = composers.recall(&of, true);
    assert!(matches!(nothing.as_slice(), [Wanted::Explain(_)]));
    sent(&mut composers, &of, "first", 1);
    sent(&mut composers, &of, "second", 2);
    assert_eq!(text(&composers, &of), "", "a sent text leaves the composer");
    composers.insert(&of, "half a thought");

    composers.recall(&of, true);
    assert_eq!(text(&composers, &of), "second");
    composers.recall(&of, true);
    assert_eq!(text(&composers, &of), "first");
    composers.recall(&of, true);
    assert_eq!(text(&composers, &of), "first", "the oldest is the end");
    composers.recall(&of, false);
    assert_eq!(text(&composers, &of), "second");
    composers.recall(&of, false);
    assert_eq!(text(&composers, &of), "half a thought");
    assert!(composers.recall(&of, false).is_empty(), "nothing is later");
    assert_eq!(text(&composers, &of), "half a thought");
}

#[test]
fn a_recalled_text_that_is_edited_is_what_is_being_written() {
    let (mut composers, of) = opened();
    sent(&mut composers, &of, "first", 1);
    composers.recall(&of, true);
    composers.insert(&of, "!");
    assert!(composers.recall(&of, false).is_empty());
    assert_eq!(text(&composers, &of), "first!");
    // A send the Host refuses is not among what was sent.
    composers.send(&of);
    composers.answered(&of, Asked::Save, Ok(ran(json!({ "at": 2 }))));
    let refused = ClientError::Daemon {
        code: 429,
        message: "Slow mode".into(),
        remediation: None,
    };
    composers.answered(&of, Asked::Send, Err(refused));
    composers.recall(&of, true);
    assert_eq!(text(&composers, &of), "first");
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

#[test]
fn resizing_a_composer_keeps_its_cursor_inside_the_visible_body_and_its_draft() {
    use crate::tokens::{Chrome, Theme};
    use ratatui::{buffer::Buffer, layout::Rect};

    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let theme = Theme::narrowest().expect("theme").with_chrome(chrome);
        for written in ["x", "界", "unfinished\nsecond line 🎉"] {
            let (mut composers, of) = opened();
            composers.insert(&of, written);
            let before = composers.text(&of).expect("draft").clone();
            for (width, height) in [(120, 10), (24, 40), (1, 3), (0, 0), (40, 1), (120, 10)] {
                let area = Rect::new(3, 4, width, height);
                let cursor = composers.draw(
                    &of,
                    "Conversation",
                    true,
                    &theme,
                    area,
                    &mut Buffer::empty(area),
                );
                if let Some(cursor) = cursor {
                    assert!(area.contains(cursor), "{width}x{height}: {cursor:?}");
                    assert!(cursor.y > area.y, "cursor must not cover the title");
                }
                assert_eq!(composers.text(&of), Some(&before));
            }
        }
    }
}
