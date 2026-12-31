use super::tests::{area_of, pane, row};
use super::*;

#[test]
fn three_in_a_row_are_thirds() {
    let layout = row(&[1, 2]).split(pane(2), Side::Right, pane(3)).unwrap();
    assert_eq!(layout.tiled(), [pane(1), pane(2), pane(3)]);
    for id in [1, 2, 3] {
        assert_eq!(area_of(&layout, id).width, 40);
    }
    // The new pane stands beside the one split, on the side asked.
    let layout = layout.split(pane(1), Side::Left, pane(4)).unwrap();
    assert_eq!(layout.tiled(), [pane(4), pane(1), pane(2), pane(3)]);
    for id in [1, 2, 3, 4] {
        assert_eq!(area_of(&layout, id).width, 30);
    }
}

/// An area that does not begin at the origin, of a width three does not
/// halve: 81 cells in three are 27 each.
#[test]
fn thirds_of_an_odd_width_away_from_the_origin() {
    let stage = Area {
        x: 4,
        y: 2,
        width: 81,
        height: 24,
    };
    let layout = row(&[1, 2]).split(pane(2), Side::Right, pane(3)).unwrap();
    let placed: Vec<(u16, u16)> = layout
        .place(stage)
        .into_iter()
        .map(|(_, area)| (area.x, area.width))
        .collect();
    assert_eq!(placed, [(4, 27), (31, 27), (58, 27)]);
}

#[test]
fn a_column_of_three_is_thirds_too() {
    let layout = row(&[1]).split(pane(1), Side::Down, pane(2)).unwrap();
    let layout = layout.split(pane(1), Side::Down, pane(3)).unwrap();
    assert_eq!(layout.tiled(), [pane(1), pane(3), pane(2)]);
    let heights: Vec<u16> = [1, 3, 2].map(|id| area_of(&layout, id).height).to_vec();
    assert_eq!(heights.iter().sum::<u16>(), 40);
    assert!(
        heights.iter().all(|height| (13..=14).contains(height)),
        "{heights:?}"
    );
}

#[test]
fn splitting_in_a_row_whose_shares_were_set_halves_only_the_pane_split() {
    let layout = row(&[1, 2]).resize(pane(1), Side::Right, 100).unwrap();
    let layout = layout.split(pane(2), Side::Right, pane(3)).unwrap();
    assert_eq!(area_of(&layout, 1).width, 72);
    assert_eq!(area_of(&layout, 2).width, 24);
    assert_eq!(area_of(&layout, 3).width, 24);
}

#[test]
fn splitting_across_a_row_halves_only_the_pane_split() {
    let layout = row(&[1, 2, 3]).split(pane(2), Side::Down, pane(4)).unwrap();
    for id in [1, 2, 3, 4] {
        assert_eq!(area_of(&layout, id).width, 40);
    }
    assert_eq!(area_of(&layout, 2).height, 20);
    assert_eq!(area_of(&layout, 4).height, 20);
    assert_eq!(area_of(&layout, 1).height, 40);
}

/// A row made equal by hand is equal, and the next split keeps it so.
#[test]
fn a_row_made_equal_again_splits_in_equal_parts() {
    let layout = row(&[1, 2]).resize(pane(1), Side::Right, 100).unwrap();
    let layout = layout
        .equalised()
        .split(pane(1), Side::Right, pane(3))
        .unwrap();
    assert_eq!(layout.tiled(), [pane(1), pane(3), pane(2)]);
    for id in [1, 2, 3] {
        assert_eq!(area_of(&layout, id).width, 40);
    }
}

/// A minimised pane of the row is one of its equal parts: it comes back to
/// the same share as the others.
#[test]
fn a_minimised_pane_of_an_equal_row_stays_equal_through_a_split() {
    let layout = row(&[1, 2]).minimise(pane(2)).unwrap();
    let layout = layout.split(pane(1), Side::Right, pane(3)).unwrap();
    assert_eq!(area_of(&layout, 1).width, 60);
    assert_eq!(area_of(&layout, 3).width, 60);
    let layout = layout.restore(pane(2)).unwrap();
    for id in [1, 2, 3] {
        assert_eq!(area_of(&layout, id).width, 40);
    }
}
