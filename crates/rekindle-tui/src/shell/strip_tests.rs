use rekindle_workspace::arrangement::{Arrangement, ClientId, LayoutOp};
use rekindle_workspace::session::{Op, Session, SessionId, SessionName};
use rekindle_workspace::target::{TabKey, Target};
use rekindle_workspace::workspace::Change;

use super::*;

const STAGE: Rect = Rect::new(22, 1, 84, 20);

/// Four panes, each in a column of its own.
fn columns() -> (Workspace, Vec<PaneId>) {
    let id = SessionId::try_from("a".repeat(32)).expect("an id");
    let name = SessionName::try_from("main".to_owned()).expect("a name");
    let mut workspace = Workspace::new(Session::new(id, name), &Arrangement::default());
    let mut panes = Vec::new();
    let mut change = |change| {
        let changed = workspace.apply(change, ClientId(1)).expect("it applies");
        workspace = changed.workspace;
        panes.extend(changed.opened);
    };
    for target in [
        Target::Threads,
        Target::Activity,
        Target::Threads,
        Target::Activity,
    ] {
        change(Change::Session(Op::OpenPane { target, kept: true }));
    }
    // Refused as no change when they stand like that already.
    let columns = Change::Layout {
        tab: TabKey::Home,
        op: LayoutOp::Columns,
    };
    if let Ok(changed) = workspace.apply(columns, ClientId(1)) {
        workspace = changed.workspace;
    }
    (workspace, panes)
}

fn go_to(view: &mut Viewpoint, workspace: &Workspace, pane: PaneId) {
    view.focus(workspace.session().pane(pane).expect("it is open"));
    follow(view, workspace, STAGE);
}

fn whole(view: &Viewpoint, workspace: &Workspace) -> Vec<PaneId> {
    let strip = Strip::of(view, workspace, STAGE);
    let whole = strip.whole().map(|(pane, _)| pane).collect();
    whole
}

#[test]
fn a_pane_gone_to_is_shown_whole_with_a_little_of_the_next() {
    let (workspace, panes) = columns();
    let mut view = Viewpoint::default();
    go_to(&mut view, &workspace, panes[0]);
    let strip = Strip::of(&view, &workspace, STAGE);
    assert!(!strip.alone);
    assert!(strip.panes.iter().all(|(_, area)| area.width >= NARROWEST));
    assert_eq!(strip.more(), (false, true));
    assert_eq!(whole(&view, &workspace), panes[..2]);
    // The third is cut by the edge.
    assert_eq!(strip.visible().count(), 3);

    go_to(&mut view, &workspace, panes[2]);
    assert!(whole(&view, &workspace).contains(&panes[2]));
    assert_eq!(Strip::of(&view, &workspace, STAGE).visible().count(), 4);

    go_to(&mut view, &workspace, panes[3]);
    assert!(whole(&view, &workspace).contains(&panes[3]));
    assert_eq!(Strip::of(&view, &workspace, STAGE).more(), (true, false));

    go_to(&mut view, &workspace, panes[0]);
    assert_eq!(whole(&view, &workspace), panes[..2]);
}

#[test]
fn what_the_user_scrolled_to_stays_until_the_pane_takes_a_key() {
    let (workspace, panes) = columns();
    let mut view = Viewpoint::default();
    go_to(&mut view, &workspace, panes[0]);
    let away = Strip::of(&view, &workspace, STAGE).moved(i16::MAX);
    view.scroll_to(away);
    follow(&mut view, &workspace, STAGE);
    assert_eq!(view.scrolled(), away);
    assert!(!whole(&view, &workspace).contains(&panes[0]));
    view.reveal = Reveal::IfHidden;
    follow(&mut view, &workspace, STAGE);
    assert!(whole(&view, &workspace).contains(&panes[0]));
}

#[test]
fn a_border_on_screen_is_found_where_it_is_drawn() {
    let (workspace, panes) = columns();
    let mut view = Viewpoint::default();
    go_to(&mut view, &workspace, panes[3]);
    let strip = Strip::of(&view, &workspace, STAGE);
    let (before, shown) = strip.whole().next().expect("a whole pane");
    let layout = view.layout(&workspace);
    let cell = strip.cell((shown.right() - 1, shown.y));
    let border = layout.border_at(to_area(strip.area), cell);
    assert_eq!(border.map(|border| border.before), Some(before));
}
