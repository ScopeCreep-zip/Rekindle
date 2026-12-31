use std::time::Duration;

use proptest::prelude::*;
use ratatui::layout::Rect;

use super::{Motions, SLIDE};

const STAGE: Rect = Rect::new(0, 0, 120, 40);
const LEFT: Rect = Rect::new(0, 0, 60, 40);
const RIGHT: Rect = Rect::new(60, 0, 60, 40);
const NARROW: Rect = Rect::new(0, 0, 40, 40);

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// One thing, placed at `LEFT` at time zero.
fn placed() -> Motions<u8> {
    let mut motions = Motions::new(false);
    motions.settle(STAGE, &[(1, LEFT)], ms(0));
    motions
}

#[test]
fn a_new_thing_is_in_place_at_once_and_owes_no_frame() {
    let motions = placed();
    assert_eq!(motions.at(&1, ms(0)), Some(LEFT));
    assert!(!motions.moving(ms(0)));
    assert_eq!(motions.at(&2, ms(0)), None, "never placed");
}

#[test]
fn a_thing_given_another_place_slides_there_and_ends_exactly() {
    let mut motions = placed();
    motions.settle(STAGE, &[(1, RIGHT)], ms(1_000));
    assert_eq!(
        motions.at(&1, ms(1_000)),
        Some(LEFT),
        "it starts where it was"
    );
    assert!(motions.moving(ms(1_000)));
    let half = motions.at(&1, ms(1_060)).expect("placed");
    assert!(half.x > LEFT.x && half.x < RIGHT.x, "{half:?}");
    assert_eq!((half.y, half.height), (0, 40), "what does not change stays");
    // At the end, and at any time after it, it is where it goes.
    let end = ms(1_000) + SLIDE;
    assert_eq!(motions.at(&1, end), Some(RIGHT));
    assert_eq!(motions.at(&1, end + ms(5_000)), Some(RIGHT));
    assert!(!motions.moving(end));
    assert!(motions.moving(end.saturating_sub(ms(1))));
}

#[test]
fn a_second_move_starts_where_the_thing_is_drawn() {
    let mut motions = placed();
    motions.settle(STAGE, &[(1, RIGHT)], ms(0));
    let on_the_way = motions.at(&1, ms(40)).expect("placed");
    motions.settle(STAGE, &[(1, NARROW)], ms(40));
    assert_eq!(motions.at(&1, ms(40)), Some(on_the_way), "no jump");
    assert_eq!(motions.at(&1, ms(40) + SLIDE), Some(NARROW));
}

#[test]
fn drawing_again_on_the_way_does_not_begin_the_slide_again() {
    let mut motions = placed();
    motions.settle(STAGE, &[(1, RIGHT)], ms(0));
    for now in [10, 50, 90, 119] {
        motions.settle(STAGE, &[(1, RIGHT)], ms(now));
    }
    assert_eq!(motions.at(&1, SLIDE), Some(RIGHT), "it ends when it was to");
    assert!(!motions.moving(SLIDE));
}

#[test]
fn another_stage_ends_every_slide() {
    let mut motions = placed();
    motions.settle(STAGE, &[(1, RIGHT)], ms(0));
    let smaller = Rect::new(0, 0, 80, 24);
    let there = Rect::new(0, 0, 80, 24);
    motions.settle(smaller, &[(1, there)], ms(30));
    assert_eq!(motions.at(&1, ms(30)), Some(there));
    assert!(!motions.moving(ms(30)));
}

#[test]
fn with_no_motion_everything_is_where_it_goes() {
    let mut motions = Motions::new(true);
    motions.settle(STAGE, &[(1, LEFT)], ms(0));
    motions.settle(STAGE, &[(1, RIGHT)], ms(10));
    assert_eq!(motions.at(&1, ms(10)), Some(RIGHT));
    assert!(!motions.moving(ms(10)));
}

#[test]
fn what_is_gone_is_forgotten_and_comes_back_in_place() {
    let mut motions = placed();
    motions.settle(STAGE, &[(2, RIGHT)], ms(10));
    assert_eq!(motions.at(&1, ms(10)), None);
    assert!(!motions.moving(ms(10)));
    motions.settle(STAGE, &[(1, NARROW), (2, RIGHT)], ms(20));
    assert_eq!(
        motions.at(&1, ms(20)),
        Some(NARROW),
        "no slide from a place long left"
    );
}

#[test]
fn a_bottom_anchored_entrance_never_rounds_beyond_the_terminal() {
    let stage = Rect::new(0, 0, 58, 37);
    let destination = Rect::new(0, 28, 58, 9);
    let mut motions = Motions::new(false);
    motions.introduce(stage, 0u8, Rect::new(0, 37, 58, 0));
    motions.settle(stage, &[(0, destination)], Duration::ZERO);
    let half_step = motions
        .at(&0, Duration::from_micros(24_720))
        .expect("entrance");
    assert_eq!(half_step, Rect::new(0, 32, 58, 5));
    for micros in 0..=120_000 {
        let drawn = motions
            .at(&0, Duration::from_micros(micros))
            .expect("entrance");
        assert_eq!(drawn.bottom(), stage.bottom(), "{micros}us: {drawn:?}");
        assert!(drawn.y >= stage.y);
    }
}

proptest! {
    /// Wherever a slide is, it is between where it was and where it goes,
    /// never goes back, and ends exactly.
    #[test]
    fn a_slide_stays_between_its_ends_and_never_goes_back(
        from in (0u16..500, 0u16..200, 0u16..500, 0u16..200),
        to in (0u16..500, 0u16..200, 0u16..500, 0u16..200),
        began in 0u64..10_000,
    ) {
        let rect = |(x, y, width, height)| Rect::new(x, y, width, height);
        let (from, to) = (rect(from), rect(to));
        let mut motions = Motions::new(false);
        motions.settle(STAGE, &[(1u8, from)], ms(0));
        motions.settle(STAGE, &[(1u8, to)], ms(began));
        let inside = |at: u16, a: u16, b: u16| (a.min(b)..=a.max(b)).contains(&at);
        let mut before = from;
        for step in 0..=120 {
            let at = motions.at(&1, ms(began + step)).expect("placed");
            prop_assert!(inside(at.x, from.x, to.x) && inside(at.y, from.y, to.y));
            prop_assert!(inside(at.width, from.width, to.width));
            prop_assert!(inside(at.height, from.height, to.height));
            prop_assert!(at.x.abs_diff(to.x) <= before.x.abs_diff(to.x));
            prop_assert!(at.width.abs_diff(to.width) <= before.width.abs_diff(to.width));
            before = at;
        }
        prop_assert_eq!(before, to);
    }
}
