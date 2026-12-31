use proptest::prelude::*;

use super::*;
use crate::fixture::{channel, community, group, peer, session_id, thread};

fn name(text: &str) -> SessionName {
    SessionName::try_from(text.to_owned()).expect("a valid name")
}

fn session() -> Session {
    Session::new(session_id('0'), name("main"))
}

fn in_channel(letter: char, digit: char) -> Target {
    Target::Channel {
        community: community(letter),
        channel: channel(digit),
    }
}

fn open(target: Target) -> Op {
    Op::OpenPane {
        target,
        kept: false,
    }
}

fn applied(session: &Session, ops: impl IntoIterator<Item = Op>) -> Session {
    ops.into_iter().fold(session.clone(), |session, op| {
        session.apply(op).expect("an accepted change").session
    })
}

#[test]
fn a_new_session_has_only_its_home_tab() {
    assert_eq!(session().tabs().collect::<Vec<_>>(), [TabKey::Home]);
}

#[test]
fn opening_a_channel_opens_its_community_too() {
    let applied = session().apply(open(in_channel('a', '1'))).unwrap();
    assert_eq!(applied.opened, [PaneId(1)]);
    assert_eq!(applied.session.revision(), Revision(1));
    let tab = TabKey::Community(community('a'));
    assert_eq!(applied.session.panes(&tab).unwrap().len(), 1);
}

#[test]
fn a_refused_change_keeps_the_revision() {
    let session = applied(&session(), [Op::OpenTab(community('a'))]);
    for (op, refusal) in [
        (Op::OpenTab(community('a')), Refusal::TabOpen),
        (Op::CloseTab(community('b')), Refusal::NoSuchTab),
        (Op::Forget(community('b')), Refusal::NoSuchTab),
        (Op::ClosePane(PaneId(7)), Refusal::NoSuchPane),
        (Op::Keep(PaneId(7)), Refusal::NoSuchPane),
        (Op::Reopen, Refusal::NothingClosed),
        (Op::Rename(name("main")), Refusal::Unchanged),
    ] {
        assert_eq!(session.apply(op), Err(refusal));
    }
    assert_eq!(session.revision(), Revision(1));
}

#[test]
fn a_pane_stays_in_its_tab() {
    let session = applied(&session(), [open(in_channel('a', '1'))]);
    let show = |target| Op::Show {
        pane: PaneId(1),
        target,
    };
    assert_eq!(
        session.apply(show(in_channel('b', '1'))),
        Err(Refusal::OtherTab)
    );
    assert_eq!(
        session.apply(show(in_channel('a', '1'))),
        Err(Refusal::Unchanged)
    );
    let session = applied(&session, [show(in_channel('a', '2'))]);
    assert_eq!(
        session.pane(PaneId(1)).unwrap().target,
        in_channel('a', '2')
    );
}

#[test]
fn a_pane_is_kept_once() {
    let session = applied(&session(), [open(in_channel('a', '1'))]);
    assert!(!session.pane(PaneId(1)).unwrap().kept);
    let session = applied(&session, [Op::Keep(PaneId(1))]);
    assert!(session.pane(PaneId(1)).unwrap().kept);
    assert_eq!(session.apply(Op::Keep(PaneId(1))), Err(Refusal::Unchanged));
}

#[test]
fn a_reopened_tab_returns_to_its_place_with_new_pane_ids() {
    let session = applied(
        &session(),
        [
            open(in_channel('a', '1')),
            Op::OpenTab(community('b')),
            Op::CloseTab(community('a')),
        ],
    );
    let reopened = session.apply(Op::Reopen).unwrap();
    assert_eq!(reopened.opened, [PaneId(2)]);
    assert!(reopened.session.pane(PaneId(2)).unwrap().kept);
    assert_eq!(
        reopened.session.tabs().nth(1),
        Some(TabKey::Community(community('a')))
    );
}

#[test]
fn a_forgotten_community_is_not_offered_again() {
    let opened = applied(&session(), [open(in_channel('a', '1'))]);
    for earlier in [Op::ClosePane(PaneId(1)), Op::CloseTab(community('a'))] {
        let session = applied(&opened, [earlier, Op::Forget(community('a'))]);
        assert!(!session.can_reopen());
        assert_eq!(session.tabs().count(), 1);
    }
}

#[test]
fn a_friends_panes_follow_their_key_also_when_closed() {
    let direct = |digit| Target::Direct { peer: peer(digit) };
    let session = applied(
        &session(),
        [
            open(direct('1')),
            open(direct('1')),
            Op::ClosePane(PaneId(2)),
        ],
    );
    let rekey = Op::Rekey {
        from: peer('1'),
        to: peer('2'),
    };
    let session = applied(&session, [rekey.clone()]);
    assert_eq!(session.pane(PaneId(1)).unwrap().target, direct('2'));
    assert_eq!(session.apply(rekey), Err(Refusal::Unchanged));
    let session = applied(&session, [Op::Reopen]);
    assert_eq!(session.pane(PaneId(3)).unwrap().target, direct('2'));
}

#[test]
fn a_name_is_trimmed_and_bounded() {
    assert_eq!(name("  release ").as_str(), "release");
    assert!(SessionName::try_from("  ".to_owned()).is_err());
    assert!(SessionName::try_from("x".repeat(MAX_SESSION_NAME + 1)).is_err());
    assert!(SessionName::try_from("a\u{1b}[2J".to_owned()).is_err());
}

#[test]
fn damaged_sessions_are_refused() {
    let good = applied(&session(), [open(in_channel('a', '1'))]);
    let json = serde_json::to_value(&good).unwrap();
    assert_eq!(
        serde_json::from_value::<Session>(json.clone()).unwrap(),
        good
    );

    let mut reused = json.clone();
    reused["nextPane"] = 1.into();
    assert!(serde_json::from_value::<Session>(reused).is_err());

    let mut repeated = json.clone();
    let tab = repeated["communities"][0].clone();
    repeated["communities"].as_array_mut().unwrap().push(tab);
    assert!(serde_json::from_value::<Session>(repeated).is_err());
}

#[test]
fn an_unreadable_pane_costs_only_itself() {
    let good = applied(
        &session(),
        [
            open(in_channel('a', '1')),
            open(in_channel('a', '2')),
            open(in_channel('a', '3')),
            Op::ClosePane(PaneId(3)),
        ],
    );
    let notice = Target::Unreadable {
        tab: TabKey::Community(community('a')),
    };
    let elsewhere = serde_json::to_value(in_channel('b', '1')).unwrap();
    for damage in [serde_json::json!({ "hologram": 7 }), elsewhere] {
        let mut json = serde_json::to_value(&good).unwrap();
        json["communities"][0]["panes"][0]["target"] = damage;
        json["closed"][0] = serde_json::json!("nonsense");
        let read = serde_json::from_value::<Session>(json).unwrap();
        assert_eq!(read.pane(PaneId(1)).unwrap().target, notice);
        assert_eq!(read.pane(PaneId(2)), good.pane(PaneId(2)));
        assert!(!read.can_reopen());
    }
}

#[test]
fn an_unreadable_pane_can_be_used_again_and_is_not_reopened() {
    let good = applied(&session(), [open(in_channel('a', '1'))]);
    let mut json = serde_json::to_value(&good).unwrap();
    json["communities"][0]["panes"][0]["target"] = serde_json::json!(null);
    let read = serde_json::from_value::<Session>(json).unwrap();

    let shown = Op::Show {
        pane: PaneId(1),
        target: in_channel('a', '2'),
    };
    let shown = applied(&read, [shown]);
    assert_eq!(shown.pane(PaneId(1)).unwrap().target, in_channel('a', '2'));

    let closed = applied(&read, [Op::ClosePane(PaneId(1))]);
    assert!(!closed.can_reopen());
    let notice = Target::Unreadable { tab: TabKey::Home };
    assert_eq!(closed.apply(open(notice)), Err(Refusal::NothingToShow));
}

fn target() -> impl Strategy<Value = Target> {
    let community = || proptest::sample::select(vec!['a', 'b', 'c']).prop_map(community);
    let digit = || proptest::sample::select(vec!['1', '2', '3']);
    prop_oneof![
        (community(), digit()).prop_map(|(community, digit)| Target::Channel {
            community,
            channel: channel(digit),
        }),
        (community(), digit()).prop_map(|(community, digit)| Target::Thread {
            community,
            thread: thread(digit),
        }),
        community().prop_map(|community| Target::Members { community }),
        digit().prop_map(|digit| Target::Direct { peer: peer(digit) }),
        digit().prop_map(|digit| Target::Group {
            group: group(digit)
        }),
        Just(Target::Threads),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let community = || proptest::sample::select(vec!['a', 'b', 'c']).prop_map(community);
    let pane = || (1..12_u64).prop_map(PaneId);
    prop_oneof![
        1 => community().prop_map(Op::OpenTab),
        1 => community().prop_map(Op::CloseTab),
        1 => community().prop_map(Op::Forget),
        1 => (community(), 0..5_usize).prop_map(|(community, to)| Op::MoveTab { community, to }),
        3 => (target(), any::<bool>()).prop_map(|(target, kept)| Op::OpenPane { target, kept }),
        1 => pane().prop_map(Op::ClosePane),
        1 => pane().prop_map(Op::Keep),
        1 => (pane(), target()).prop_map(|(pane, target)| Op::Show { pane, target }),
        1 => Just(Op::Reopen),
        1 => Just(Op::Rekey { from: peer('1'), to: peer('2') }),
    ]
}

proptest! {
    #[test]
    fn every_reachable_session_keeps_its_invariants(ops in prop::collection::vec(op(), 0..60)) {
        let mut session = session();
        for op in ops {
            let Ok(next) = session.apply(op) else {
                continue;
            };
            prop_assert_eq!(next.session.revision(), session.revision().next());
            prop_assert!(next.opened.iter().all(|id| session.pane(*id).is_none()));
            session = next.session;
            prop_assert_eq!(session.check(), Ok(()));
            prop_assert_eq!(session.tabs().next(), Some(TabKey::Home));
        }
    }
}
