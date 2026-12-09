use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::ipc::Channel;

use super::super::skin_reveal::LOAD_LIMIT;
use super::allocation::{set_allocation_staged, AllocationWidget};
use super::{Show, SkinRevealEffect, State};

const HREF: &str = "skin://same-skin";

struct AllocationWindow {
    sensitive: Cell<bool>,
    accept_focus: Cell<bool>,
    focus_on_map: Cell<bool>,
    opacity: Cell<f64>,
    skip_taskbar: bool,
}

impl AllocationWidget for AllocationWindow {
    fn set_sensitive(&self, sensitive: bool) {
        self.sensitive.set(sensitive);
    }

    fn set_accept_focus(&self, accept_focus: bool) {
        self.accept_focus.set(accept_focus);
    }

    fn set_opacity(&self, opacity: f64) {
        self.opacity.set(opacity);
    }

    fn set_focus_on_map(&self, focus_on_map: bool) {
        self.focus_on_map.set(focus_on_map);
    }
}

#[test]
fn staged_then_revealed_window_keeps_its_taskbar_entry() {
    let window = AllocationWindow {
        sensitive: Cell::new(true),
        accept_focus: Cell::new(true),
        focus_on_map: Cell::new(true),
        opacity: Cell::new(1.0),
        skip_taskbar: false,
    };

    set_allocation_staged(&window, true, Show::Background);
    assert!(!window.sensitive.get());
    assert!(!window.accept_focus.get());
    assert!(!window.focus_on_map.get());
    assert_eq!(window.opacity.get().to_bits(), 0.0_f64.to_bits());
    assert!(!window.skip_taskbar);

    set_allocation_staged(&window, false, Show::Background);
    assert!(window.sensitive.get());
    assert!(window.accept_focus.get());
    assert!(window.focus_on_map.get());
    assert_eq!(window.opacity.get().to_bits(), 1.0_f64.to_bits());
    assert!(!window.skip_taskbar);
}

#[test]
fn a_user_opened_window_is_focus_eligible_at_map_and_reveal() {
    let window = AllocationWindow {
        sensitive: Cell::new(true),
        accept_focus: Cell::new(true),
        focus_on_map: Cell::new(true),
        opacity: Cell::new(1.0),
        skip_taskbar: false,
    };

    set_allocation_staged(&window, true, Show::First);
    assert!(window.sensitive.get());
    assert!(window.accept_focus.get());
    assert!(window.focus_on_map.get());
    assert_eq!(window.opacity.get().to_bits(), 0.0_f64.to_bits());

    set_allocation_staged(&window, false, Show::First);
    assert!(window.sensitive.get());
    assert!(window.accept_focus.get());
    assert!(window.focus_on_map.get());
    assert_eq!(window.opacity.get().to_bits(), 1.0_f64.to_bits());
}

fn begin(state: &mut State, now: Instant) -> String {
    state
        .begin_apply(1, "same", HREF, Channel::new(|_| Ok(())), now)
        .unwrap()
}

#[test]
fn delivered_switch_expires_even_without_a_webview_start() {
    let mut state = State::default();
    let now = Instant::now();
    let (end, _) = state.deliver("same".into(), HREF.into(), now);

    assert_eq!(end, now + LOAD_LIMIT);
    let before = end.checked_sub(Duration::from_millis(1)).unwrap();
    assert!(state.expire_apply(before).is_none());
    let expired = state.expire_apply(end).unwrap();
    assert_eq!(expired.skin, "same");
    assert!(expired.started.is_none());
    assert!(state.expire_apply(end).is_none());

    let notified = Arc::new(AtomicBool::new(false));
    let sent = Arc::clone(&notified);
    let late = Channel::new(move |_| {
        sent.store(true, Ordering::Relaxed);
        Ok(())
    });
    assert!(state.begin_apply(1, "same", HREF, late, end).is_none());
    assert!(notified.load(Ordering::Relaxed));
}

#[test]
fn a_webview_start_does_not_extend_the_delivered_deadline() {
    let mut state = State::default();
    let now = Instant::now();
    let (end, _) = state.deliver("same".into(), HREF.into(), now);
    let before = end.checked_sub(Duration::from_millis(1)).unwrap();
    let started = begin(&mut state, before);

    assert!(!state.finish_apply(&started, Some(HREF.into()), end));
    assert!(state.expire_apply(end).unwrap().started.is_some());
}

#[test]
fn a_live_duplicate_of_a_snapshot_needs_no_new_watchdog() {
    let mut state = State::default();
    let now = Instant::now();
    assert!(state.expects_delivery("same", HREF));
    state.deliver("same".into(), HREF.into(), now);
    assert!(!state.expects_delivery("same", HREF));
    let started = begin(&mut state, now);
    assert!(state.finish_apply(&started, Some(HREF.into()), now));
    assert!(!state.expects_delivery("same", HREF));
    assert!(state.expects_delivery("same", "skin://new-content"));
}

#[test]
fn a_superseded_switch_cannot_claim_or_commit_the_new_delivery() {
    let mut state = State::default();
    let now = Instant::now();
    let (_, superseded) = state.deliver("same".into(), HREF.into(), now);
    let old = begin(&mut state, now);
    let next_href = "skin://new-skin";
    let (_, active) = state.deliver("other".into(), next_href.into(), now);

    assert!(superseded.is_cancelled());
    assert!(state
        .begin_apply(2, "same", HREF, Channel::new(|_| Ok(())), now)
        .is_none());
    assert!(!state.finish_apply(&old, Some(HREF.into()), now));
    assert!(!active.is_cancelled());

    let new = state
        .begin_apply(3, "other", next_href, Channel::new(|_| Ok(())), now)
        .unwrap();
    assert!(state.finish_apply(&new, Some(next_href.into()), now));
    assert!(active.is_cancelled());
}

#[test]
fn a_finish_from_before_reload_cannot_commit_the_new_document() {
    let mut state = State::default();
    let now = Instant::now();
    assert!(state.gate.request(now, Show::First).is_some());
    state.deliver("same".into(), HREF.into(), now);
    let old = begin(&mut state, now);
    state.new_document();
    let (_, watchdog) = state.deliver("same".into(), HREF.into(), now);
    let active = begin(&mut state, now);

    assert!(!state.finish_apply(&old, Some(HREF.into()), now));
    assert_eq!(state.gate.poll(now), SkinRevealEffect::Wait);
    assert!(!watchdog.is_cancelled());

    assert!(state.finish_apply(&active, Some(HREF.into()), now));
    assert!(watchdog.is_cancelled());
    assert_eq!(state.gate.poll(now), SkinRevealEffect::Skinned(Show::First));
}

#[test]
fn an_uncommitted_finish_from_before_reload_keeps_the_new_watchdog() {
    let mut state = State::default();
    let now = Instant::now();
    state.deliver("same".into(), HREF.into(), now);
    let old = begin(&mut state, now);
    state.new_document();
    let (_, watchdog) = state.deliver("same".into(), HREF.into(), now);
    let active = begin(&mut state, now);

    assert!(!state.finish_apply(&old, None, now));
    assert!(!watchdog.is_cancelled());

    assert!(!state.finish_apply(&active, None, now));
    assert!(watchdog.is_cancelled());
    assert!(state.apply.is_none());
}

/// Starts `serial` for `skin` at `href` as `start_apply` does: a delivery of
/// its own where `claim` grants one, then the claim.
fn start(
    state: &mut State,
    serial: u32,
    skin: &str,
    href: &str,
    framed: bool,
    now: Instant,
) -> Option<String> {
    let _ = state.claim(serial, skin, href, framed, now);
    state.begin_apply(serial, skin, href, Channel::new(|_| Ok(())), now)
}

#[test]
fn an_unframed_window_s_rapid_switches_link_the_last_one() {
    // Settings or the profile: native delivers nothing; each document start
    // is the newest switch. A, B and C start before any earlier finish.
    let mut state = State::default();
    let now = Instant::now();
    let a = start(&mut state, 1, "a", "skin://a", false, now).expect("A claims");
    let b = start(&mut state, 2, "b", "skin://b", false, now).expect("B replaces pending A");
    // A's aborted finish arrives after B began: it cannot clear B.
    assert!(!state.finish_apply(&a, None, now));
    let c = start(&mut state, 3, "c", "skin://c", false, now).expect("C replaces pending B");
    assert!(!state.finish_apply(&b, None, now));
    assert!(!state.finish_apply(&a, Some("skin://a".into()), now));
    // The last switch is the one committed.
    assert!(state.finish_apply(&c, Some("skin://c".into()), now));
    assert!(state.gate.committed_to("skin://c"));
}

#[test]
fn an_unframed_window_s_older_start_cannot_replace_a_newer_one() {
    let mut state = State::default();
    let now = Instant::now();
    let b = start(&mut state, 2, "b", "skin://b", false, now).expect("B claims");
    assert!(start(&mut state, 1, "a", "skin://a", false, now).is_none());
    assert!(state.finish_apply(&b, Some("skin://b".into()), now));
}

#[test]
fn a_framed_window_s_stale_start_cannot_replace_native_s_delivery() {
    // Native delivered C to the buddy list; a start for an older sheet
    // (the document's first snapshot, say) is refused, not delivered.
    let mut state = State::default();
    let now = Instant::now();
    let (_, active) = state.deliver("c".into(), "skin://c".into(), now);
    assert!(start(&mut state, 5, "a", "skin://a", true, now).is_none());
    assert!(!active.is_cancelled());
    let c = start(&mut state, 6, "c", "skin://c", true, now).expect("C claims");
    assert!(state.finish_apply(&c, Some("skin://c".into()), now));
}
