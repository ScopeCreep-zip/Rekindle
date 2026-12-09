use rekindle_types::intent::{
    IntentClass, IntentKind, IntentReview, Notifies, ProofRequired, Reversibility, Subject,
};
use rekindle_types::subscription_events::SubscriptionEvent;

use super::{IntentId, ReviewFocus, Update};

#[test]
fn only_a_backend_hold_publication_requests_a_raise() {
    let id = IntentId(uuid::Uuid::nil());
    let review = IntentReview {
        intent_id: id,
        kind: IntentKind::ReinitiateSession,
        class: IntentClass::TrustChanging,
        subject: Subject::Named {
            name: "Contact".into(),
        },
        facts: vec![],
        escalations: vec![],
        reversibility: Reversibility::Never,
        notifies: Notifies::Nobody,
        proof: ProofRequired::Acknowledge,
        expires_at_ms: 1_000,
        acknowledgement: None,
        cancel_sends: false,
    };
    assert!(Update::for_event(&SubscriptionEvent::IntentPending {
        review: review.clone(),
        hold_id: None,
    })
    .is_none());
    assert!(matches!(
        Update::for_event(&SubscriptionEvent::IntentPending { review, hold_id: Some(id) }),
        Some(Update::RaiseBuddyList { hold_id, intent_id }) if hold_id == id && intent_id == id
    ));
    assert!(matches!(
        Update::for_event(&SubscriptionEvent::HeldReviews(vec![])),
        Some(Update::Reconcile)
    ));
}

#[test]
fn a_newer_review_keeps_the_original_return_target_until_it_settles() {
    let mut focus = ReviewFocus::default();
    focus.raised(Some("community".into()));
    focus.raised(None);
    assert_eq!(focus.return_target(true), None);
    assert!(!focus.returning_to("community", true));
    assert_eq!(focus.return_target(false), Some("community"));
    assert!(focus.returning_to("community", false));
    assert_eq!(focus.return_target(false), None);
}

#[test]
fn closing_the_origin_discards_the_target_even_if_the_label_is_reused() {
    let mut focus = ReviewFocus::default();
    focus.raised(Some("chat".into()));
    focus.closed("chat");
    focus.raised(None);
    assert_eq!(focus.return_target(false), None);
}

#[test]
fn an_expired_or_answered_ring_no_longer_blocks_return() {
    let mut focus = ReviewFocus::default();
    focus.ring("expired".into(), 100);
    focus.ring("answered".into(), 200);
    focus.ring("incoming".into(), 300);
    assert!(focus.rings_waiting(100, |id| id != "answered"));
    assert!(!focus.ring_pending("answered", 100, |_| true));
    assert!(!focus.rings_waiting(300, |_| true));
}
