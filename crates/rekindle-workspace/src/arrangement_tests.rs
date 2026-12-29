use super::*;
use crate::fixture::{channel, community, session_id};
use crate::session::{Op, SessionName};
use crate::target::Target;

const ME: ClientId = ClientId(1);

fn session(ops: impl IntoIterator<Item = Op>) -> Session {
    let name = SessionName::try_from("main".to_owned()).expect("a valid name");
    ops.into_iter()
        .fold(Session::new(session_id('0'), name), |session, op| {
            session.apply(op).expect("an accepted change").session
        })
}

fn open(digit: char) -> Op {
    Op::OpenPane {
        target: Target::Channel {
            community: community('a'),
            channel: channel(digit),
        },
        kept: true,
    }
}

fn tab() -> TabKey {
    TabKey::Community(community('a'))
}

fn minimised(arrangement: &Arrangement, pane: PaneId) -> Arrangement {
    arrangement
        .placed(&tab(), LayoutOp::Minimise(pane), ME)
        .expect("an accepted change")
        .expect("a change")
}

#[test]
fn panes_opened_elsewhere_join_and_closed_ones_leave() {
    let before = session([open('1'), open('2')]);
    let arrangement = Arrangement::default().reconciled(&before);
    assert_eq!(arrangement.layout(&tab()).tiled(), [PaneId(1), PaneId(2)]);
    assert_eq!(arrangement.reconciled(&before), arrangement);

    let after = session([open('1'), open('2'), Op::ClosePane(PaneId(1)), open('3')]);
    let placed = arrangement.reconciled(&after).layout(&tab());
    assert_eq!(placed.tiled(), [PaneId(2), PaneId(3)]);
}

#[test]
fn a_closed_tabs_layout_goes_when_it_can_no_longer_be_reopened() {
    let arrangement = Arrangement::default().reconciled(&session([open('1')]));
    let close = || [open('1'), Op::CloseTab(community('a'))];
    let closed = arrangement.reconciled(&session(close()));
    assert_eq!(closed.layout(&tab()), arrangement.layout(&tab()));

    let left = close().into_iter().chain([Op::Forget(community('a'))]);
    let forgotten = closed.reconciled(&session(left));
    assert_eq!(forgotten.layout(&tab()), Layout::new());
}

#[test]
fn a_minimised_pane_stays_minimised() {
    let session = session([open('1'), open('2')]);
    let arrangement = minimised(&Arrangement::default().reconciled(&session), PaneId(2));
    let layout = arrangement.reconciled(&session).layout(&tab());
    assert_eq!(layout.minimised(), [PaneId(2)]);
}

#[test]
fn an_arrangement_reads_back_with_its_earlier_layouts() {
    let session = session([open('1'), open('2')]);
    let first = Arrangement::default().reconciled(&session);
    let json = serde_json::to_string(&minimised(&first, PaneId(2))).unwrap();
    let read = serde_json::from_str::<Arrangement>(&json).unwrap();
    let undone = read.undone(&session, &tab()).expect("an earlier layout");
    assert_eq!(undone.layout(&tab()), first.layout(&tab()));
}

#[test]
fn only_the_last_layouts_are_kept() {
    let session = session([open('1'), open('2')]);
    let mut arrangement = Arrangement::default().reconciled(&session);
    for _ in 0..MAX_UNDO {
        arrangement = minimised(&arrangement, PaneId(2));
        arrangement = arrangement
            .placed(&tab(), LayoutOp::Restore(PaneId(2)), ME)
            .unwrap()
            .unwrap();
    }
    let mut steps = 0;
    while let Some(earlier) = arrangement.undone(&session, &tab()) {
        arrangement = earlier;
        steps += 1;
    }
    assert_eq!(steps, MAX_UNDO);
}
