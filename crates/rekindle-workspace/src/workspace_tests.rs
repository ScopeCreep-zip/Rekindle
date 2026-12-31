use proptest::prelude::*;

use super::*;
use crate::fixture::{channel, community, peer, session_id};
use crate::layout::Layout;
use crate::session::SessionName;

const ME: ClientId = ClientId(1);
const OTHER: ClientId = ClientId(2);

fn tab() -> TabKey {
    TabKey::Community(community('a'))
}

fn in_channel(digit: char) -> Target {
    Target::Channel {
        community: community('a'),
        channel: channel(digit),
    }
}

/// Panes 1 and 2 side by side in one tab.
fn two_panes() -> Workspace {
    let name = SessionName::try_from("main".to_owned()).expect("a valid name");
    let empty = Workspace::new(Session::new(session_id('0'), name), &Arrangement::default());
    let first = Change::Session(Op::OpenPane {
        target: in_channel('1'),
        kept: true,
    });
    done(&done(&empty, first, ME), beside(1, '2'), ME)
}

fn beside(pane: u64, digit: char) -> Change {
    Change::OpenBeside {
        target: in_channel(digit),
        kept: true,
        beside: PaneId(pane),
        side: Side::Right,
    }
}

fn layout_op(op: LayoutOp) -> Change {
    Change::Layout { tab: tab(), op }
}

fn wider(pane: u64) -> Change {
    layout_op(LayoutOp::Resize {
        pane: PaneId(pane),
        side: Side::Right,
        step: 20,
    })
}

fn done(workspace: &Workspace, change: Change, by: ClientId) -> Workspace {
    workspace
        .apply(change, by)
        .expect("an accepted change")
        .workspace
}

fn layout(workspace: &Workspace) -> Layout {
    workspace.arrangement().layout(&tab())
}

#[test]
fn a_pane_opens_with_its_place_in_one_revision() {
    let start = two_panes();
    let changed = start.apply(beside(1, '3'), ME).unwrap();
    assert_eq!(changed.opened, [PaneId(3)]);
    assert_eq!(
        layout(&changed.workspace).tiled(),
        [PaneId(1), PaneId(3), PaneId(2)]
    );
    assert_eq!(
        changed.workspace.session().revision(),
        start.session().revision().next()
    );
}

#[test]
fn a_refused_place_opens_nothing() {
    let start = done(&two_panes(), layout_op(LayoutOp::Minimise(PaneId(1))), ME);
    assert_eq!(
        start.apply(beside(1, '3'), ME),
        Err(Refused::Layout(LayoutError::Minimised))
    );
    assert_eq!(
        start.apply(beside(9, '3'), ME),
        Err(Refused::Session(Refusal::NoSuchPane))
    );
    let elsewhere = Change::OpenBeside {
        target: Target::Direct { peer: peer('1') },
        kept: true,
        beside: PaneId(2),
        side: Side::Right,
    };
    assert_eq!(
        start.apply(elsewhere, ME),
        Err(Refused::Session(Refusal::OtherTab))
    );
}

#[test]
fn a_change_of_nothing_is_refused() {
    let even = done(&two_panes(), wider(1), ME);
    let even = done(&even, layout_op(LayoutOp::Equalise), ME);
    assert_eq!(
        even.apply(layout_op(LayoutOp::Equalise), ME),
        Err(Refused::Session(Refusal::Unchanged))
    );
}

#[test]
fn holding_a_resize_key_is_one_undo_step() {
    let start = two_panes();
    let resized = (0..10).fold(start.clone(), |now, _| done(&now, wider(1), ME));
    let undone = done(&resized, Change::UndoLayout(tab()), ME);
    assert_eq!(layout(&undone), layout(&start));
    assert_eq!(
        undone.apply(Change::UndoLayout(tab()), ME),
        Err(Refused::NothingToUndo)
    );
}

#[test]
fn another_terminals_gesture_is_its_own_step() {
    let mine = done(&two_panes(), wider(1), ME);
    let theirs = done(&mine, wider(1), OTHER);
    let undone = done(&theirs, Change::UndoLayout(tab()), ME);
    assert_eq!(layout(&undone), layout(&mine));
}

#[test]
fn something_between_two_resizes_ends_the_gesture() {
    let resized = done(&two_panes(), wider(1), ME);
    let opened = done(&resized, beside(2, '3'), ME);
    let again = done(&opened, wider(1), ME);
    let undone = done(&again, Change::UndoLayout(tab()), ME);
    assert_eq!(layout(&undone), layout(&opened));
}

#[test]
fn undo_neither_closes_nor_reopens_a_pane() {
    let resized = done(&two_panes(), wider(1), ME);
    let opened = done(&resized, beside(2, '3'), ME);
    let undone = done(&opened, Change::UndoLayout(tab()), ME);
    assert!(undone.session().pane(PaneId(3)).is_some());
    assert!(layout(&undone).is_tiled(PaneId(3)));

    let closed = done(&resized, Change::Session(Op::ClosePane(PaneId(2))), ME);
    assert_eq!(
        closed.apply(Change::UndoLayout(tab()), ME),
        Err(Refused::NothingToUndo)
    );
}

#[test]
fn a_reopened_tab_looks_as_it_did() {
    let stage = crate::layout::Area {
        x: 0,
        y: 0,
        width: 120,
        height: 40,
    };
    let areas = |workspace: &Workspace| {
        let placed = layout(workspace).place(stage);
        placed.into_iter().map(|(_, area)| area).collect::<Vec<_>>()
    };
    let before = done(&two_panes(), wider(1), ME);
    let before = done(&before, beside(2, '3'), ME);
    let before = done(&before, layout_op(LayoutOp::Minimise(PaneId(3))), ME);

    let closed = done(&before, Change::Session(Op::CloseTab(community('a'))), ME);
    let reopened = closed.apply(Change::Session(Op::Reopen), ME).unwrap();
    assert_eq!(reopened.opened, [PaneId(4), PaneId(5), PaneId(6)]);
    assert_eq!(areas(&reopened.workspace), areas(&before));
    assert_eq!(layout(&reopened.workspace).minimised(), [PaneId(6)]);
}

fn change() -> impl Strategy<Value = Change> {
    let pane = || (1..9_u64).prop_map(PaneId);
    let digit = || proptest::sample::select(vec!['1', '2', '3']);
    let side = || proptest::sample::select(Side::ALL.to_vec());
    prop_oneof![
        (digit(), pane(), side()).prop_map(|(digit, beside, side)| Change::OpenBeside {
            target: in_channel(digit),
            kept: false,
            beside,
            side,
        }),
        digit().prop_map(|digit| Change::Session(Op::OpenPane {
            target: in_channel(digit),
            kept: false,
        })),
        pane().prop_map(|pane| Change::Session(Op::ClosePane(pane))),
        Just(Change::Session(Op::CloseTab(community('a')))),
        Just(Change::Session(Op::Reopen)),
        pane().prop_map(|pane| layout_op(LayoutOp::Minimise(pane))),
        pane().prop_map(|pane| layout_op(LayoutOp::Restore(pane))),
        (pane(), side()).prop_map(|(pane, side)| layout_op(LayoutOp::ToEdge { pane, side })),
        (pane(), side(), 1..300_u16).prop_map(|(pane, side, step)| layout_op(LayoutOp::Resize {
            pane,
            side,
            step
        })),
        (pane(), pane()).prop_map(|(pane, with)| layout_op(LayoutOp::Swap { pane, with })),
        Just(Change::UndoLayout(tab())),
    ]
}

proptest! {
    #[test]
    fn what_is_open_and_what_is_placed_always_agree(
        changes in prop::collection::vec((change(), 1..3_u64), 0..60),
    ) {
        let mut workspace = two_panes();
        for (change, client) in changes {
            let revision = workspace.session().revision();
            let Ok(next) = workspace.apply(change, ClientId(client)) else {
                continue;
            };
            workspace = next.workspace;
            prop_assert_eq!(workspace.session().revision(), revision.next());
            for tab in workspace.session().tabs() {
                let open = workspace.session().panes(&tab).unwrap_or_default();
                let mut open: Vec<PaneId> = open.iter().map(|pane| pane.id).collect();
                let mut placed = workspace.arrangement().layout(&tab).panes();
                open.sort_unstable();
                placed.sort_unstable();
                prop_assert_eq!(open, placed);
            }
        }
        let json = serde_json::to_string(&workspace).unwrap();
        let read = serde_json::from_str::<Workspace>(&json).unwrap();
        prop_assert_eq!(read.session(), workspace.session());
        for tab in workspace.session().tabs() {
            prop_assert_eq!(read.arrangement().layout(&tab), workspace.arrangement().layout(&tab));
        }
    }
}
