use super::*;

fn draft(text: &str) -> Draft {
    Draft {
        text: text.to_owned(),
        caret: u32::try_from(text.chars().count()).unwrap(),
        reply_to: None,
    }
}

fn stored(text: &str, revision: u64) -> StoredDraft {
    StoredDraft {
        draft: draft(text),
        revision,
    }
}

fn send_hello() -> ComposerEffect {
    ComposerEffect::Send {
        revision: 1,
        draft: draft("hello"),
    }
}

/// `hello` typed, stored at revision 1, and sent: the answer is awaited.
fn sending() -> Composer {
    let typed = Composer::default().step(ComposerEvent::Edited(draft("hello")));
    let submitted = typed.next.step(ComposerEvent::Submitted);
    assert_eq!(submitted.effects, [], "it is stored before it is sent");
    let saved = submitted.next.step(ComposerEvent::Saved(DraftSaved::At(1)));
    assert_eq!(saved.effects, [send_hello()]);
    saved.next
}

#[test]
fn a_lost_answer_is_settled_by_the_draft() {
    let lost = sending().step(ComposerEvent::Unanswered);
    assert_eq!(lost.effects, [ComposerEffect::Read]);
    let sent = lost.next.step(ComposerEvent::Read(stored("", 2)));
    assert!(!sent.next.is_sending());
    assert_eq!(sent.effects, []);

    let not_sent = sending().step(ComposerEvent::Read(stored("hello", 1)));
    assert_eq!(not_sent.effects, [send_hello()]);
}

#[test]
fn a_refusal_returns_the_text_with_what_was_typed_since() {
    let typed = sending().step(ComposerEvent::Edited(draft("more"))).next;
    let refused = typed.step(ComposerEvent::Refused("slow down".to_owned()));
    assert_eq!(refused.next.text(), &draft("hello\nmore"));
    assert_eq!(
        refused.effects,
        [
            ComposerEffect::Save {
                from: 1,
                draft: draft("hello\nmore")
            },
            ComposerEffect::Explain("slow down".to_owned()),
        ]
    );
}

#[test]
fn a_text_typed_elsewhere_stops_the_send_and_neither_is_lost() {
    let typed = Composer::default().step(ComposerEvent::Edited(draft("mine")));
    let submitted = typed.next.step(ComposerEvent::Submitted).next;
    let met = submitted.step(ComposerEvent::Saved(DraftSaved::Stale(stored("theirs", 9))));
    assert_eq!(met.next.text(), &draft("theirs\nmine"));
    assert!(!met.next.is_sending());
}
