use proptest::prelude::*;

use super::*;

const STAGE: Area = Area {
    x: 0,
    y: 0,
    width: 120,
    height: 40,
};

pub(super) fn pane(id: u64) -> PaneId {
    PaneId(id)
}

/// Panes side by side with equal shares, whatever adding each one gave it.
pub(super) fn row(ids: &[u64]) -> Layout {
    ids.iter()
        .fold(Layout::new(), |layout, id| {
            layout.add(pane(*id)).expect("a new pane fits")
        })
        .equalised()
}

pub(super) fn area_of(layout: &Layout, id: u64) -> Area {
    layout
        .place(STAGE)
        .into_iter()
        .find(|(p, _)| *p == pane(id))
        .map(|(_, area)| area)
        .expect("the pane is tiled")
}

#[test]
fn splitting_before_a_pane_puts_the_new_one_first() {
    let layout = row(&[1]).split(pane(1), Side::Up, pane(2)).unwrap();
    assert_eq!(layout.tiled(), [pane(2), pane(1)]);
    assert_eq!(area_of(&layout, 2).y, 0);
    assert_eq!(area_of(&layout, 1).y, 20);
}

#[test]
fn a_closed_pane_leaves_its_space_to_its_siblings_alone() {
    let layout = row(&[1, 2]).split(pane(2), Side::Down, pane(3)).unwrap();
    let before = area_of(&layout, 1);
    let layout = layout.close(pane(3)).unwrap();
    assert_eq!(area_of(&layout, 1), before);
    assert_eq!(area_of(&layout, 2).height, 40);
}

#[test]
fn a_refused_operation_names_its_reason() {
    let layout = row(&[1, 2]).minimise(pane(2)).unwrap();
    assert_eq!(layout.add(pane(1)), Err(LayoutError::PaneExists));
    assert_eq!(layout.add(pane(2)), Err(LayoutError::PaneExists));
    assert_eq!(layout.close(pane(9)), Err(LayoutError::NoSuchPane));
    assert_eq!(
        layout.split(pane(2), Side::Left, pane(3)),
        Err(LayoutError::Minimised)
    );
    assert_eq!(layout.restore(pane(1)), Err(LayoutError::NotMinimised));
    assert_eq!(layout.restore(pane(9)), Err(LayoutError::NoSuchPane));
    assert_eq!(
        layout.resize(pane(1), Side::Right, 50),
        Err(LayoutError::NoBorder)
    );
}

#[test]
fn a_full_layout_refuses_one_more_and_counts_minimised_panes() {
    let last = u64::try_from(MAX_PANES).unwrap();
    let ids: Vec<u64> = (1..=last).collect();
    let layout = row(&ids).minimise(pane(1)).unwrap();
    assert_eq!(layout.add(pane(last + 1)), Err(LayoutError::Full));
    assert!(layout.close(pane(1)).unwrap().add(pane(last + 1)).is_ok());
}

#[test]
fn a_minimised_pane_leaves_its_space_to_its_row_in_proportion() {
    // Shares 3, 1, 1: without the last, three quarters and one quarter.
    let layout = row(&[1, 2]).resize(pane(1), Side::Right, 100).unwrap();
    let layout = layout.split(pane(2), Side::Right, pane(3)).unwrap();
    let layout = layout.minimise(pane(3)).unwrap();
    assert_eq!(area_of(&layout, 1).width, 90);
    assert_eq!(area_of(&layout, 2).width, 30);
}

#[test]
fn a_minimised_pane_keeps_its_place_while_its_neighbours_change() {
    let layout = row(&[1, 2, 3, 4]).minimise(pane(3)).unwrap();
    let layout = layout.close(pane(2)).unwrap().restore(pane(3)).unwrap();
    assert_eq!(layout.tiled(), [pane(1), pane(3), pane(4)]);
}

#[test]
fn the_dock_lists_panes_in_the_order_they_were_minimised() {
    let layout = row(&[1, 2, 3]);
    let layout = layout.minimise(pane(3)).unwrap().minimise(pane(1)).unwrap();
    assert_eq!(layout.minimised(), [pane(3), pane(1)]);
}

/// 1 | (2 / 3) | 4: the middle counts as one column.
#[test]
fn equal_sizes_count_a_crossing_split_as_one() {
    let layout = row(&[1, 2, 4]).split(pane(2), Side::Down, pane(3)).unwrap();
    let layout = layout.equalised();
    for id in [1, 2, 4] {
        assert_eq!(area_of(&layout, id).width, 40);
    }
}

#[test]
fn a_key_moves_a_nested_border_as_far_as_an_outer_one() {
    // 1 over (2 | 3), all beside 4: the inner border spans half the stage.
    let layout = row(&[1, 4]).split(pane(1), Side::Down, pane(2)).unwrap();
    let layout = layout.split(pane(2), Side::Right, pane(3)).unwrap();
    let inner = layout.resize(pane(2), Side::Right, 100).unwrap();
    let outer = layout.resize(pane(1), Side::Right, 100).unwrap();
    assert_eq!(area_of(&inner, 2).width - area_of(&layout, 2).width, 12);
    assert_eq!(area_of(&outer, 1).width - area_of(&layout, 1).width, 12);
}

#[test]
fn a_border_moves_past_a_minimised_neighbour() {
    let layout = row(&[1, 2, 3]).minimise(pane(2)).unwrap();
    let wider = layout.resize(pane(1), Side::Right, 100).unwrap();
    assert_eq!(area_of(&wider, 1).width, 72);
    assert_eq!(area_of(&wider, 3).width, 48);
}

#[test]
fn the_only_pane_can_be_minimised_and_restored() {
    let layout = row(&[1]);
    let empty = layout.minimise(pane(1)).unwrap();
    assert_eq!(empty.tiled(), Vec::new());
    assert_eq!(empty.restore(pane(1)).unwrap(), layout);
}

#[test]
fn a_border_moves_the_way_the_key_names() {
    let layout = row(&[1, 2]);
    let wider = layout.resize(pane(1), Side::Right, 100).unwrap();
    assert_eq!(area_of(&wider, 1).width, 72);
    // Pane 2 has no border on its right, so its left one moves right.
    let narrower = layout.resize(pane(2), Side::Right, 100).unwrap();
    assert_eq!(area_of(&narrower, 2).width, 48);
}

#[test]
fn a_border_stops_at_the_smallest_share() {
    let mut layout = row(&[1, 2]);
    let refusal = loop {
        match layout.resize(pane(1), Side::Right, 100) {
            Ok(next) => layout = next,
            Err(refusal) => break refusal,
        }
    };
    assert_eq!(refusal, LayoutError::SmallestShare);
    assert_eq!(area_of(&layout, 2).width, 6);
}

#[test]
fn a_neighbour_touches_the_pane_it_is_beside() {
    // 1 | 2
    //   | 3
    let layout = row(&[1, 2]).split(pane(2), Side::Down, pane(3)).unwrap();
    let from_3 = |side| layout.neighbour(pane(3), side, STAGE, &[], None);
    assert_eq!(from_3(Side::Left), Some(pane(1)));
    assert_eq!(from_3(Side::Up), Some(pane(2)));
    assert_eq!(from_3(Side::Right), None);
    assert_eq!(from_3(Side::Down), None);
}

#[test]
fn of_two_neighbours_the_one_used_last_wins() {
    let layout = row(&[1, 2]).split(pane(2), Side::Down, pane(3)).unwrap();
    // The cursor is level with 2 throughout, and use still decides.
    let right_of_1 =
        |used: &[PaneId]| layout.neighbour(pane(1), Side::Right, STAGE, used, Some((5, 2)));
    assert_eq!(right_of_1(&[pane(1), pane(3), pane(2)]), Some(pane(3)));
    assert_eq!(right_of_1(&[pane(1), pane(2), pane(3)]), Some(pane(2)));
}

#[test]
fn of_two_unused_neighbours_the_one_level_with_the_cursor_wins() {
    let layout = row(&[1, 2]).split(pane(2), Side::Down, pane(3)).unwrap();
    let from_row = |y| layout.neighbour(pane(1), Side::Right, STAGE, &[], Some((5, y)));
    assert_eq!(from_row(19), Some(pane(2)));
    assert_eq!(from_row(20), Some(pane(3)));
}

/// The case Helix handles by climbing its tree: 2 is last in its own row, and
/// another column still lies to its right.
#[test]
fn a_neighbour_is_found_outside_the_panes_own_row() {
    let layout = row(&[1, 9]).split(pane(1), Side::Down, pane(8)).unwrap();
    let layout = layout.split(pane(1), Side::Right, pane(2)).unwrap();
    assert_eq!(
        layout.neighbour(pane(2), Side::Right, STAGE, &[], None),
        Some(pane(9))
    );
}

fn between(before: u64, after: u64) -> Border {
    Border {
        before: pane(before),
        after: pane(after),
    }
}

#[test]
fn a_border_is_the_last_cell_of_the_pane_before_it() {
    // 1 | 2
    //   | 3
    let layout = row(&[1, 2]).split(pane(2), Side::Down, pane(3)).unwrap();
    let at = |cell| layout.border_at(STAGE, cell);
    assert_eq!(at((59, 30)), Some(between(1, 2)));
    assert_eq!(at((60, 30)), None);
    assert_eq!(at((80, 19)), Some(between(2, 3)));
    assert_eq!(at((119, 5)), None, "the right edge of the stage");
    assert_eq!(at((80, 39)), None, "the bottom edge of the stage");
}

#[test]
fn a_dragged_border_lands_under_the_pointer() {
    let layout = row(&[1, 2, 3]);
    let border = between(1, 2);
    for x in [20, 33, 60] {
        let share = layout.share_at(border, STAGE, (x, 0)).unwrap();
        let dragged = layout.drag(border, share).unwrap();
        assert_eq!(area_of(&dragged, 1).width, x + 1);
        assert_eq!(area_of(&dragged, 3), area_of(&layout, 3));
    }
}

/// 1 | ((2 | 3) over 4): moving the outer border resizes the right side as a
/// whole, so the border inside it moves in proportion.
#[test]
fn a_part_beside_a_moved_border_is_resized_as_a_whole() {
    let layout = row(&[1, 2]).split(pane(2), Side::Down, pane(4)).unwrap();
    let layout = layout.split(pane(2), Side::Right, pane(3)).unwrap();
    let layout = layout.resize(pane(1), Side::Right, 100).unwrap();
    assert_eq!(area_of(&layout, 1).width, 72);
    assert_eq!(area_of(&layout, 2).width, 24);
    assert_eq!(area_of(&layout, 3).width, 24);
}

#[test]
fn a_border_whose_pane_has_gone_is_refused() {
    let layout = row(&[1, 2, 3]).close(pane(2)).unwrap();
    assert_eq!(layout.drag(between(1, 2), 500), Err(LayoutError::NoBorder));
    let layout = row(&[1, 2, 3]);
    assert_eq!(layout.drag(between(1, 3), 500), Err(LayoutError::NoBorder));
    assert_eq!(layout.even_row(between(3, 2)), Err(LayoutError::NoBorder));
}

#[test]
fn evening_a_row_leaves_the_others_alone() {
    let layout = row(&[1, 2]).split(pane(2), Side::Down, pane(3)).unwrap();
    let layout = layout.resize(pane(1), Side::Right, 100).unwrap();
    let uneven = layout.resize(pane(2), Side::Down, 100).unwrap();
    let evened = uneven.even_row(between(1, 2)).unwrap();
    assert_eq!(area_of(&evened, 1).width, 60);
    assert_eq!(area_of(&evened, 2).height, area_of(&uneven, 2).height);
}

#[test]
fn a_pane_moved_to_an_edge_spans_it() {
    // 1 | (2 over 3), with 3 moved to the bottom: (1 | 2) over 3.
    let layout = row(&[1, 2]).split(pane(2), Side::Down, pane(3)).unwrap();
    let layout = layout.to_edge(pane(3), Side::Down).unwrap();
    assert_eq!(area_of(&layout, 3).width, 120);
    assert_eq!(area_of(&layout, 3).height, 20);
    assert_eq!(area_of(&layout, 1).width, 60);
    assert_eq!(
        layout.to_edge(pane(3), Side::Down),
        Err(LayoutError::AtEdge)
    );
    assert_eq!(
        row(&[1]).to_edge(pane(1), Side::Left),
        Err(LayoutError::AtEdge)
    );
}

#[test]
fn damaged_data_is_not_a_layout() {
    for (damage, json) in [
        (
            "repeated pane",
            r#"{"root":{"split":{"axis":"row","children":[[1,{"pane":1}],[1,{"pane":1}]]}},"minimised":[]}"#,
        ),
        (
            "a minimised pane with no place",
            r#"{"root":{"pane":1},"minimised":[2]}"#,
        ),
        (
            "a pane minimised twice",
            r#"{"root":{"pane":1},"minimised":[1,1]}"#,
        ),
        (
            "zero share",
            r#"{"root":{"split":{"axis":"row","children":[[0,{"pane":1}],[1,{"pane":2}]]}},"minimised":[]}"#,
        ),
        (
            "empty split",
            r#"{"root":{"split":{"axis":"row","children":[]}},"minimised":[]}"#,
        ),
    ] {
        assert!(
            serde_json::from_str::<Layout>(json).is_err(),
            "accepted a layout with {damage}"
        );
    }
}

#[derive(Debug, Clone)]
enum Op {
    Add,
    Split(usize, Side),
    Close(usize),
    Swap(usize, usize),
    Minimise(usize),
    Restore(usize),
    Resize(usize, Side, u16),
    Equalise,
    MainAndStack(usize),
    Columns,
}

fn side() -> impl Strategy<Value = Side> {
    proptest::sample::select(Side::ALL.to_vec())
}

fn op() -> impl Strategy<Value = Op> {
    let pick = 0..16_usize;
    prop_oneof![
        1 => Just(Op::Add),
        6 => (pick.clone(), side()).prop_map(|(at, side)| Op::Split(at, side)),
        2 => pick.clone().prop_map(Op::Close),
        1 => (pick.clone(), pick.clone()).prop_map(|(a, b)| Op::Swap(a, b)),
        2 => pick.clone().prop_map(Op::Minimise),
        2 => pick.clone().prop_map(Op::Restore),
        2 => (pick.clone(), side(), 1..400_u16)
            .prop_map(|(at, side, by)| Op::Resize(at, side, by)),
        1 => Just(Op::Equalise),
        1 => pick.prop_map(Op::MainAndStack),
        1 => Just(Op::Columns),
    ]
}

/// Apply `ops` to a layout of one pane, skipping refusals; each new pane takes
/// the next id.
fn run(ops: &[Op]) -> Layout {
    let mut next_id = 0;
    let mut new = || {
        next_id += 1;
        pane(next_id)
    };
    let first = Layout::new().add(new()).expect("the first pane fits");
    ops.iter().fold(first, |layout, op| {
        let panes = layout.panes();
        let at = |index: usize| {
            panes
                .get(index % panes.len().max(1))
                .copied()
                .unwrap_or(pane(0))
        };
        let result = match *op {
            Op::Add => layout.add(new()),
            Op::Split(index, side) => layout.split(at(index), side, new()),
            Op::Close(index) => layout.close(at(index)),
            Op::Swap(a, b) => layout.swap(at(a), at(b)),
            Op::Minimise(index) => layout.minimise(at(index)),
            Op::Restore(index) => layout.restore(at(index)),
            Op::Resize(index, side, step) => layout.resize(at(index), side, step),
            Op::Equalise => Ok(layout.equalised()),
            Op::MainAndStack(index) => layout.main_and_stack(at(index)),
            Op::Columns => Ok(layout.in_columns()),
        };
        result.unwrap_or(layout)
    })
}

/// The split that `pane` is a child of itself.
fn parent_of(node: &Node, pane: PaneId) -> Option<&node::Split> {
    let Node::Split(split) = node else {
        return None;
    };
    if split.shares().any(|(_, child)| *child == Node::Pane(pane)) {
        return Some(split);
    }
    split.shares().find_map(|(_, child)| parent_of(child, pane))
}

/// The row or column of `layout` that `pane` stands in.
fn row_of(layout: &Layout, pane: PaneId) -> Option<&node::Split> {
    layout.root.as_ref().and_then(|root| parent_of(root, pane))
}

fn check_tree(node: &Node) -> Result<(), TestCaseError> {
    if let Node::Split(split) = node {
        for (weight, child) in split.shares() {
            prop_assert!(weight > 0);
            if let Node::Split(inner) = child {
                prop_assert_ne!(inner.axis(), split.axis());
            }
            check_tree(child)?;
        }
    }
    Ok(())
}

proptest! {
    #[test]
    fn every_reachable_layout_keeps_its_invariants(ops in prop::collection::vec(op(), 0..40)) {
        let layout = run(&ops);
        prop_assert_eq!(layout.check(), Ok(()));
        if let Some(root) = &layout.root {
            check_tree(root)?;
        }
    }

    #[test]
    fn panes_cover_any_stage_exactly(
        ops in prop::collection::vec(op(), 0..30),
        x in 0..50_u16,
        y in 0..50_u16,
        width in 0..90_u16,
        height in 0..50_u16,
    ) {
        let layout = run(&ops);
        let stage = Area { x, y, width, height };
        let placed = layout.place(stage);
        prop_assert_eq!(placed.len(), layout.tiled().len());
        let mut owners = vec![0_u32; usize::from(width) * usize::from(height)];
        for (_, area) in &placed {
            for row in area.y..area.y + area.height {
                for column in area.x..area.x + area.width {
                    prop_assert!(row >= y && column >= x);
                    prop_assert!(row < y + height && column < x + width);
                    owners[usize::from(row - y) * usize::from(width) + usize::from(column - x)] += 1;
                }
            }
        }
        if !placed.is_empty() {
            prop_assert!(owners.iter().all(|count| *count == 1));
        }
    }

    #[test]
    fn minimise_then_restore_changes_nothing(
        ops in prop::collection::vec(op(), 1..24),
        pick in 0..16_usize,
    ) {
        let layout = run(&ops);
        let tiled = layout.tiled();
        prop_assume!(!tiled.is_empty());
        let chosen = tiled[pick % tiled.len()];
        let back = layout.minimise(chosen).unwrap().restore(chosen).unwrap();
        prop_assert_eq!(back, layout);
    }

    /// A split moves only the row it adds to. In a row along the split whose
    /// shares are all equal, the row stays equal with one more in it, and
    /// nothing outside that row moves. Anywhere else the pane split is
    /// halved and no other pane moves at all.
    #[test]
    fn splitting_moves_only_the_row_it_adds_to(
        ops in prop::collection::vec(op(), 1..24),
        pick in 0..16_usize,
        side in side(),
    ) {
        let layout = run(&ops);
        let tiled = layout.tiled();
        prop_assume!(!tiled.is_empty());
        let at = tiled[pick % tiled.len()];
        let new = pane(1000);
        let after = layout.split(at, side, new).unwrap();
        let equal_row = row_of(&layout, at)
            .filter(|row| row.axis() == side.axis())
            .filter(|row| row.shares().all(|(weight, _)| weight == 1));
        let in_the_row: Vec<PaneId> = equal_row
            .map_or_default(|row| row.shares().flat_map(|(_, node)| node.panes()).collect());
        if let Some(row) = equal_row {
            let now = row_of(&after, new).expect("the new pane stands in a row");
            prop_assert_eq!(now.axis(), row.axis());
            prop_assert_eq!(now.shares().count(), row.shares().count() + 1);
            prop_assert!(now.shares().all(|(weight, _)| weight == 1));
        }
        let placed = after.place(STAGE);
        let unmoved = layout
            .place(STAGE)
            .into_iter()
            .filter(|(id, _)| *id != at && !in_the_row.contains(id));
        for (id, was) in unmoved {
            let now = placed.iter().find(|(other, _)| *other == id).map(|(_, area)| *area);
            let now = now.expect("a pane that was not split is still drawn");
            // Shares past the kept precision are rounded, by at most a cell.
            prop_assert!(was.x.abs_diff(now.x) <= 1 && was.y.abs_diff(now.y) <= 1);
        }
    }

    #[test]
    fn closing_keeps_every_other_pane_in_order(
        ops in prop::collection::vec(op(), 1..30),
        pick in 0..16_usize,
    ) {
        let layout = run(&ops);
        let tiled = layout.tiled();
        prop_assume!(!tiled.is_empty());
        let chosen = tiled[pick % tiled.len()];
        let expected: Vec<PaneId> = tiled.into_iter().filter(|p| *p != chosen).collect();
        prop_assert_eq!(layout.close(chosen).unwrap().tiled(), expected);
    }

    #[test]
    fn a_stored_layout_reads_back_the_same(ops in prop::collection::vec(op(), 0..40)) {
        let layout = run(&ops);
        let json = serde_json::to_string(&layout).unwrap();
        prop_assert_eq!(serde_json::from_str::<Layout>(&json).unwrap(), layout);
    }

    #[test]
    fn going_one_way_and_back_returns(ops in prop::collection::vec(op(), 1..20), side in side()) {
        let layout = run(&ops);
        for from in layout.tiled() {
            if let Some(to) = layout.neighbour(from, side, STAGE, &[from], None) {
                let back = layout.neighbour(to, side.opposite(), STAGE, &[to, from], None);
                prop_assert_eq!(back, Some(from));
            }
        }
    }

    #[test]
    fn every_pane_has_a_cell_while_the_stage_has_room(
        ops in prop::collection::vec(op(), 1..30),
        spare_width in 0..40_u16,
        spare_height in 0..20_u16,
    ) {
        let layout = run(&ops);
        let Some(root) = &layout.root else {
            return Ok(());
        };
        let needs = |axis| super::geometry::extent(root, axis, &layout.minimised);
        let stage = Area {
            x: 0,
            y: 0,
            width: u16::try_from(needs(Axis::Row)).unwrap() + spare_width,
            height: u16::try_from(needs(Axis::Column)).unwrap() + spare_height,
        };
        for (pane, area) in layout.place(stage) {
            prop_assert!(!area.is_empty(), "{pane:?} has no cell in {stage:?}");
        }
    }

    #[test]
    fn a_drag_changes_only_the_two_beside_the_border(
        ops in prop::collection::vec(op(), 1..24),
        pick in any::<prop::sample::Index>(),
        share in 0..1200_u16,
    ) {
        let layout = run(&ops);
        let borders: Vec<Border> = (0..STAGE.height)
            .flat_map(|y| (0..STAGE.width).map(move |x| (x, y)))
            .filter_map(|cell| layout.border_at(STAGE, cell))
            .collect();
        prop_assume!(!borders.is_empty());
        let dragged = layout.drag(*pick.get(&borders), share).unwrap();
        prop_assert_eq!(dragged.check(), Ok(()));
        prop_assert_eq!(dragged.tiled(), layout.tiled());
        prop_assert_eq!(dragged.minimised(), layout.minimised());
    }
}
