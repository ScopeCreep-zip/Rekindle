use std::rc::Rc;

use rekindle_types::history_place::HistoryPlace;
use rekindle_types::hybrid_time::HybridTime;

use super::{find_ignoring_case, Kept};
use crate::text::Cells;
use crate::tokens::Glyphs;

fn place(nth: u64) -> HistoryPlace {
    let time = HybridTime {
        wall_ms: 1_000 * nth,
        tick: 0,
    };
    HistoryPlace::of(time, "ann", None, i64::try_from(nth).expect("small"))
}

#[test]
fn a_message_is_laid_out_once_for_a_width_and_again_when_either_changes() {
    let kept = Kept::default();
    kept.begin();
    let first = kept.layout(&place(1), "some *words*", Cells(40), Glyphs::ASCII);
    let again = kept.layout(&place(1), "some *words*", Cells(40), Glyphs::ASCII);
    assert!(
        Rc::ptr_eq(&first, &again),
        "the same text at the same width"
    );
    let narrower = kept.layout(&place(1), "some *words*", Cells(20), Glyphs::ASCII);
    assert!(!Rc::ptr_eq(&first, &narrower), "another width");
    let edited = kept.layout(&place(1), "other words", Cells(20), Glyphs::ASCII);
    assert!(!Rc::ptr_eq(&narrower, &edited), "an edit");
    assert_eq!(kept.laid.borrow().len(), 1, "one layout a message");
}

#[test]
fn what_a_frame_does_not_ask_for_is_forgotten_after_it() {
    let kept = Kept::default();
    kept.begin();
    kept.layout(&place(1), "one", Cells(40), Glyphs::ASCII);
    kept.layout(&place(2), "two", Cells(40), Glyphs::ASCII);
    kept.end();
    assert_eq!(kept.laid.borrow().len(), 2);
    kept.begin();
    let second = kept.layout(&place(2), "two", Cells(40), Glyphs::ASCII);
    kept.end();
    assert_eq!(kept.laid.borrow().len(), 1, "the first left the screen");
    kept.begin();
    let still = kept.layout(&place(2), "two", Cells(40), Glyphs::ASCII);
    assert!(Rc::ptr_eq(&second, &still), "what stays on screen is kept");
    // A frame that shows nothing holds nothing.
    kept.end();
    kept.begin();
    kept.end();
    assert!(kept.laid.borrow().is_empty());
}

#[test]
fn a_copy_shares_no_layout() {
    let kept = Kept::default();
    kept.begin();
    kept.layout(&place(1), "one", Cells(40), Glyphs::ASCII);
    assert!(kept.clone().laid.borrow().is_empty());
}

#[test]
fn a_search_finds_text_whatever_its_case() {
    assert_eq!(find_ignoring_case("say FOUR now", "four"), Some(4..8));
    assert_eq!(find_ignoring_case("Straße", "STRASSE"), None);
    assert_eq!(find_ignoring_case("größe", "SSE"), None);
    assert_eq!(find_ignoring_case("nothing", "x"), None);
    assert_eq!(find_ignoring_case("éa", "A"), Some(2..3));
}
