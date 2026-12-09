use super::{Show, SkinRevealEffect, SkinRevealGate, LOAD_LIMIT};
use std::time::Instant;

#[test]
fn document_commit_reveals_without_native_geometry() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    gate.request(now, Show::First);
    assert_eq!(gate.poll(now), SkinRevealEffect::Wait);
    gate.commit("skin://current".to_owned(), now);
    assert_eq!(gate.poll(now), SkinRevealEffect::Skinned(Show::First));
    assert_eq!(gate.poll(now + LOAD_LIMIT), SkinRevealEffect::Wait);
}

#[test]
fn deadline_reveals_and_reports_even_without_webview_activity() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    let end = gate
        .request(now, Show::First)
        .expect("first reveal arms the deadline");
    assert_eq!(end, now + LOAD_LIMIT);
    assert_eq!(gate.poll(now), SkinRevealEffect::Wait);
    assert_eq!(
        gate.poll(end),
        SkinRevealEffect::RevealAndReportTimeout(Show::First)
    );
    gate.commit("skin://late".to_owned(), now);
    assert_eq!(gate.poll(end), SkinRevealEffect::Wait);
    gate.request(end, Show::Raise);
    assert_eq!(gate.poll(end), SkinRevealEffect::Failed(Show::Raise));
}

#[test]
fn reopen_after_reload_waits_for_the_current_document() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    gate.request(now, Show::First);
    gate.commit("skin://old".to_owned(), now);
    assert_eq!(gate.poll(now), SkinRevealEffect::Skinned(Show::First));

    gate.new_document();
    let end = gate
        .request(now, Show::Raise)
        .expect("reopen arms a deadline");
    assert_eq!(gate.poll(now), SkinRevealEffect::Wait);
    assert_eq!(gate.request(now, Show::Raise), None);
    gate.commit("skin://new".to_owned(), now);
    assert_eq!(gate.poll(now), SkinRevealEffect::Skinned(Show::Raise));
    assert_eq!(gate.poll(end), SkinRevealEffect::Wait);

    gate.new_document();
    let end = gate
        .request(end, Show::Raise)
        .expect("reopen during reload");
    assert_eq!(
        gate.poll(end),
        SkinRevealEffect::RevealAndReportTimeout(Show::Raise)
    );
}

#[test]
fn a_commit_observed_after_the_deadline_cannot_win() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    let end = gate
        .request(now, Show::Raise)
        .expect("reopen arms a deadline");
    gate.commit("skin://current".to_owned(), end);
    assert_eq!(
        gate.poll(end),
        SkinRevealEffect::RevealAndReportTimeout(Show::Raise)
    );
}

#[test]
fn timely_readiness_survives_a_delayed_ui_turn() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    let end = gate
        .request(now, Show::First)
        .expect("first reveal arms the deadline");
    gate.commit("skin://current".to_owned(), now);
    assert_eq!(gate.poll(end), SkinRevealEffect::Skinned(Show::First));
}

#[test]
fn review_focus_rechecks_at_native_reveal_after_the_skin_is_ready() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    gate.request(now, Show::Raise);
    assert_eq!(
        gate.poll_with(now, |_| panic!("still waiting for the skin")),
        SkinRevealEffect::Wait
    );
    gate.commit("skin://current".to_owned(), now);
    assert_eq!(
        gate.poll_with(now, |show| {
            assert_eq!(show, Show::Raise);
            None
        }),
        SkinRevealEffect::Skipped
    );
    assert_eq!(gate.poll(now), SkinRevealEffect::Wait);
    gate.request(now, Show::Raise);
    assert_eq!(
        gate.poll_with(now, Some),
        SkinRevealEffect::Skinned(Show::Raise)
    );
}
