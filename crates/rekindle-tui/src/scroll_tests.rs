use proptest::prelude::*;

use super::{thumb, Extent};

const fn extent(content: usize, viewport: usize, offset: usize) -> Extent {
    Extent {
        content,
        viewport,
        offset,
    }
}

#[test]
fn nothing_is_marked_when_everything_shows() {
    assert_eq!(thumb(extent(10, 10, 0), 8), 0..0);
    assert_eq!(thumb(extent(3, 10, 0), 8), 0..0);
    assert_eq!(thumb(extent(0, 0, 0), 8), 0..0);
    assert_eq!(thumb(extent(100, 0, 0), 8), 0..0);
    assert_eq!(thumb(extent(100, 10, 0), 0), 0..0);
}

#[test]
fn the_mark_is_at_each_end_only_at_that_end() {
    assert_eq!(thumb(extent(100, 10, 0), 10), 0..1);
    assert_eq!(thumb(extent(100, 10, 90), 10), 9..10);
    assert_eq!(thumb(extent(100, 10, 45), 10), 4..5);
    // One step from either end is not that end.
    assert_eq!(thumb(extent(100, 10, 1), 10), 1..2);
    assert_eq!(thumb(extent(100, 10, 89), 10), 8..9);
    // A track with no cell between its ends cannot say so.
    assert_eq!(thumb(extent(100, 50, 1), 2), 0..1);
}

#[test]
fn an_offset_past_the_end_is_the_end() {
    assert_eq!(
        thumb(extent(100, 10, 5_000), 10),
        thumb(extent(100, 10, 90), 10)
    );
    assert_eq!(thumb(extent(100, 10, usize::MAX), 10), 9..10);
}

#[test]
fn the_mark_is_as_long_as_the_part_that_shows() {
    assert_eq!(thumb(extent(40, 20, 0), 10), 0..5);
    assert_eq!(thumb(extent(40, 20, 20), 10), 5..10);
    // Never shorter than a cell, however much there is.
    assert_eq!(thumb(extent(1_000_000, 10, 0), 10), 0..1);
}

#[test]
fn the_answer_does_not_depend_on_the_unit() {
    for scale in [1, 8, 1_000] {
        let scaled = extent(200 * scale, 20 * scale, 60 * scale);
        assert_eq!(thumb(scaled, 30), thumb(extent(200, 20, 60), 30), "{scale}");
    }
}

proptest! {
    #[test]
    fn the_mark_is_always_inside_the_track(
        content in 0usize..1_000_000,
        viewport in 0usize..1_000_000,
        offset in 0usize..2_000_000,
        track in 0u16..500,
    ) {
        let mark = thumb(extent(content, viewport, offset), track);
        prop_assert!(mark.start <= mark.end && mark.end <= track);
        if content > viewport && viewport > 0 && track > 0 {
            prop_assert!(!mark.is_empty());
        }
    }

    #[test]
    fn further_in_is_never_marked_higher(
        content in 2usize..10_000,
        viewport in 1usize..100,
        a in 0usize..10_000,
        b in 0usize..10_000,
        track in 1u16..200,
    ) {
        let (near, far) = (a.min(b), a.max(b));
        let near = thumb(extent(content, viewport, near), track);
        let far = thumb(extent(content, viewport, far), track);
        prop_assert!(near.start <= far.start);
    }
}
