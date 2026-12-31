use rekindle_workspace::layout::PaneId;
use rekindle_workspace::session::SessionId;
use rekindle_workspace::target::TabKey;

use super::{Jumps, Place};
use crate::overlay::page::Page;

fn place(pane: u64) -> Place {
    Place::Session {
        session: SessionId::try_from("a".repeat(32)).expect("an id"),
        tab: TabKey::Home,
        pane: Some(PaneId(pane)),
        message: None,
    }
}

#[test]
fn a_jump_forgets_what_was_ahead_and_going_back_leads_to_where_it_left() {
    let mut jumps = Jumps::default();
    jumps.record(place(1), place(2));
    jumps.record(place(2), place(3));
    for wanted in [2, 1] {
        let at = jumps.find(false, |_| true).expect("a place before");
        assert_eq!(jumps.go(at), Some(place(wanted)));
    }
    jumps.record(place(1), place(4));
    assert_eq!(jumps.find(true, |_| true), None);
    let at = jumps.find(false, |_| true).expect("a place before");
    assert_eq!(jumps.go(at), Some(place(1)));
}

#[test]
fn a_closed_place_is_passed_over() {
    let mut jumps = Jumps::default();
    jumps.record(place(1), place(2));
    jumps.record(place(2), place(3));
    let at = jumps.find(false, |held| *held != place(2));
    assert_eq!(jumps.go(at.expect("a place before")), Some(place(1)));
}

#[test]
fn a_jump_told_twice_is_one_step_back() {
    let mut jumps = Jumps::default();
    jumps.record(place(1), place(2));
    jumps.record(place(1), place(2));
    let at = jumps.find(false, |_| true).expect("a place before");
    assert_eq!(jumps.go(at), Some(place(1)));
    assert_eq!(jumps.find(false, |_| true), None);
}

/// Pages and panes are one history, and going back through it ends.
#[test]
fn going_back_through_pages_ends_where_it_began() {
    let mut jumps = Jumps::default();
    jumps.record(place(1), Place::Page(Page::Settings));
    jumps.record(Place::Page(Page::Settings), Place::Page(Page::Profile));
    let mut seen = Vec::new();
    while let Some(at) = jumps.find(false, |_| true) {
        seen.extend(jumps.go(at));
    }
    assert_eq!(seen, [Place::Page(Page::Settings), place(1)]);
}
