use super::{Show, SkinRevealEffect, SkinRevealGate, LOAD_LIMIT};
use std::time::Instant;

#[test]
fn visible_document_start_does_not_request_a_raise() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    gate.request(now, Show::for_document(true, false).unwrap());
    gate.commit("skin://reloaded".into(), now);
    assert_eq!(gate.poll(now), SkinRevealEffect::Skinned(Show::InPlace));
}

#[test]
fn minimized_document_start_does_not_request_a_restore() {
    let now = Instant::now();
    // Platforms disagree on the visibility of a minimized window.
    for visible in [true, false] {
        let mut gate = SkinRevealGate::default();
        gate.request(now, Show::for_document(visible, true).unwrap());
        assert!(!gate.pending_reveal());
        gate.commit("skin://reloaded".into(), now);
        assert_eq!(gate.poll(now), SkinRevealEffect::Skinned(Show::InPlace));
    }
}

#[test]
fn initial_document_start_preserves_the_first_show_after_gtk_maps() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    assert_eq!(Show::for_document(false, false), None);
    gate.request(now, Show::First);
    gate.request(now, Show::for_document(true, false).unwrap());
    assert!(gate.pending_reveal());
    gate.commit("skin://initial".into(), now);
    assert_eq!(gate.poll(now), SkinRevealEffect::Skinned(Show::First));
}

#[test]
fn a_second_open_during_a_user_first_show_preserves_map_time_focus() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    gate.request(now, Show::First);
    gate.request(now, Show::Raise);
    gate.commit("skin://initial".into(), now);
    assert_eq!(gate.poll(now), SkinRevealEffect::Skinned(Show::First));
    assert_eq!(gate.poll(now), SkinRevealEffect::Wait);
}

#[test]
fn background_first_show_stays_passive_when_its_document_starts() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    gate.request(now, Show::Background);
    gate.request(now, Show::for_document(true, false).unwrap());
    assert_eq!(gate.pending_show(), Some(Show::Background));
    gate.commit("skin://initial".into(), now);
    assert_eq!(gate.poll(now), SkinRevealEffect::Skinned(Show::Background));
    assert_eq!(gate.poll(now), SkinRevealEffect::Wait);
}

#[test]
fn explicit_raise_takes_priority_during_reload() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    gate.request(now, Show::InPlace);
    gate.request(now, Show::Raise);
    gate.new_document();
    gate.request(now, Show::InPlace);
    assert!(gate.pending_reveal());
    gate.commit("skin://reloaded".into(), now);
    assert_eq!(gate.poll(now), SkinRevealEffect::Skinned(Show::Raise));
}

#[test]
fn reload_timeout_retains_the_in_place_intent() {
    let now = Instant::now();
    let mut gate = SkinRevealGate::default();
    let end = gate
        .request(now, Show::for_document(true, false).unwrap())
        .expect("reload arms a deadline");
    assert_eq!(
        gate.poll(end),
        SkinRevealEffect::RevealAndReportTimeout(Show::InPlace)
    );
    assert!(gate.failed());
}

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
