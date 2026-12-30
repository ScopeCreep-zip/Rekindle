use rekindle_types::subscription_events::ConversationRef;

use super::{Visits, MOST_VISITS};

fn dm(peer: &str) -> ConversationRef {
    ConversationRef::dm(peer)
}

fn waiting<'a>(all: &'a [(u8, &str)]) -> impl Iterator<Item = (u8, ConversationRef)> + 'a {
    all.iter().map(|(rank, peer)| (*rank, dm(peer)))
}

#[test]
fn what_was_never_gone_to_comes_first_and_the_most_pressing_of_it() {
    let mut visits = Visits::default();
    let all = [(1, "ann"), (3, "bob"), (2, "cy")];
    assert_eq!(visits.next(waiting(&all)), Some((3, dm("bob"))));
    visits.visit(dm("bob"));
    assert_eq!(visits.next(waiting(&all)), Some((2, dm("cy"))));
}

#[test]
fn one_that_stays_unread_does_not_keep_the_others_waiting() {
    let mut visits = Visits::default();
    // Bob's is the most pressing and is never read.
    let all = [(1, "ann"), (3, "bob"), (1, "cy")];
    let mut went = Vec::new();
    for _ in 0..6 {
        let (_, of) = visits.next(waiting(&all)).expect("three wait");
        visits.visit(of.clone());
        went.push(of);
    }
    let round = [dm("bob"), dm("ann"), dm("cy")];
    assert_eq!(went[..3], round);
    assert_eq!(went[3..], round, "then the one gone to longest ago");
}

#[test]
fn the_same_state_gives_the_same_answer() {
    let visits = Visits::default();
    let one = [(2, "bob"), (2, "ann")];
    let other = [(2, "ann"), (2, "bob")];
    assert_eq!(visits.next(waiting(&one)), visits.next(waiting(&other)));
    assert_eq!(visits.next(waiting(&[])), None);
}

#[test]
fn only_so_many_visits_are_remembered() {
    let mut visits = Visits::default();
    for nth in 0..=MOST_VISITS {
        visits.visit(dm(&format!("peer{nth}")));
    }
    assert_eq!(visits.when(&dm("peer0")), None, "the oldest is forgotten");
    assert_eq!(visits.when(&dm("peer1")), Some(0));
    visits.clear();
    assert_eq!(visits.when(&dm("peer1")), None);
}
