use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use rekindle_types::intent::{
    IntentClass, IntentId, IntentKind, IntentReview, Notifies, ProofRequired, Reversibility,
    Subject,
};

use super::{Review, Verdict};
use crate::a11y::Ids;
use crate::input::action::Action;
use crate::tokens::{Chrome, Theme};

fn review(proof: ProofRequired) -> Review {
    Review::new(
        IntentReview {
            intent_id: IntentId::v7(1_000, [7; 10]),
            kind: IntentKind::DeleteChannel,
            class: IntentClass::Destructive,
            subject: Subject::Channel {
                community_name: "Community".to_owned(),
                id: "1".to_owned(),
                name: "general".to_owned(),
            },
            facts: Vec::new(),
            escalations: Vec::new(),
            reversibility: Reversibility::Never,
            notifies: Notifies::Nobody,
            proof,
            expires_at_ms: 60_000,
            acknowledgement: None,
            cancel_sends: false,
        },
        None,
    )
}

#[test]
fn text_and_buttons_have_one_input_owner_and_focus_never_commits() {
    for proof in [ProofRequired::TypeSubject, ProofRequired::Passphrase] {
        for chrome in [Chrome::Quiet, Chrome::Pipes] {
            let mut review = review(proof);
            let area = Rect::new(0, 0, 40, 12);
            let theme = Theme::narrowest()
                .expect("built-in theme")
                .with_chrome(chrome);
            review.draw(&theme, area, &mut Buffer::empty(area));
            assert!(review.takes_text());
            review.insert("general");
            assert!(
                review.apply(Action::Accept).is_none(),
                "typing Enter must not commit"
            );
            assert!(review.focus_named("commit"));
            assert!(!review.takes_text());
            review.insert("must not be entered");
            let node = review.node("review".to_owned(), area, true);
            let mut ids = Ids::default();
            let numbered = ids.number(&node).expect("one focus owner");
            let focused: Vec<_> = numbered.iter().filter(|entry| entry.node.focused).collect();
            assert_eq!(focused.len(), 1);
            assert_eq!(focused[0].node.key, "commit");
            assert!(matches!(
                review.apply(Action::Accept),
                Some(Verdict::Proved(_))
            ));
        }
    }
}

#[test]
fn pointer_targets_are_the_rendered_controls() {
    let mut review = review(ProofRequired::Commit);
    let area = Rect::new(0, 0, 40, 12);
    let theme = Theme::narrowest().expect("built-in theme");
    review.draw(&theme, area, &mut Buffer::empty(area));
    let node = review.node("review".to_owned(), area, true);
    let commit = node
        .children
        .iter()
        .find(|child| child.key == "commit")
        .expect("commit control");
    assert!(review.click((commit.bounds.x, commit.bounds.y)));
    assert!(matches!(
        review.apply(Action::Accept),
        Some(Verdict::Proved(_))
    ));
}

#[test]
fn rapid_orientation_changes_preserve_proof_and_bound_every_control() {
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        for proof in [
            ProofRequired::TypeSubject,
            ProofRequired::Passphrase,
            ProofRequired::Acknowledge,
        ] {
            let mut review = review(proof);
            review.insert("general");
            let theme = Theme::narrowest().expect("theme").with_chrome(chrome);
            for (width, height) in [
                (160, 24),
                (24, 80),
                (1, 1),
                (0, 0),
                (58, 37),
                (120, 3),
                (24, 80),
                (160, 24),
            ] {
                let screen = Rect::new(3, 4, width, height);
                let cursor = review.draw(&theme, screen, &mut Buffer::empty(screen));
                assert!(cursor.is_none_or(|position| screen.contains(position)));
                for (bounds, _) in &review.controls {
                    if !bounds.is_empty() {
                        assert_eq!(bounds.intersection(screen), *bounds);
                    }
                }
                assert!(!review.click((screen.right(), screen.bottom())));
            }
            match proof {
                ProofRequired::TypeSubject => assert_eq!(review.typed.text.text, "general"),
                ProofRequired::Passphrase => assert_eq!(review.passphrase.as_str(), "general"),
                _ => {}
            }
        }
    }
}
