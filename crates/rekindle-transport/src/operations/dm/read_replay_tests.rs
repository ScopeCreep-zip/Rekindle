use rekindle_types::epoch::{Epoch, StreamPlace};

use super::ReadReplay;
use crate::operations::friend::FriendStores;

fn at(seq: u64) -> StreamPlace {
    StreamPlace {
        epoch: Epoch::restored(1),
        seq,
    }
}

#[test]
fn the_first_seq_of_an_unlock_sends_nothing_with_no_position_sent() {
    let mut replay = ReadReplay::default();
    assert_eq!(replay.route_read("p", 4), None, "nothing sent yet: a no-op");
    replay.sent("p", at(9));
    assert_eq!(replay.route_read("p", 5), Some(at(9)));
}

#[test]
fn only_a_position_that_left_this_device_is_sent_again() {
    let mut replay = ReadReplay::default();
    replay.route_read("p", 1);
    replay.sent("p", at(3));
    replay.sent("p", at(2));
    assert_eq!(
        replay.route_read("p", 2),
        Some(at(3)),
        "the latest sent, never an earlier one"
    );
    assert_eq!(
        replay.route_read("q", 7),
        None,
        "another peer's position is never theirs"
    );
}

#[test]
fn a_stale_or_equal_seq_sends_nothing() {
    let mut replay = ReadReplay::default();
    replay.sent("p", at(3));
    assert_eq!(replay.route_read("p", 6), Some(at(3)));
    assert_eq!(
        replay.route_read("p", 6),
        None,
        "the same publication read again"
    );
    assert_eq!(
        replay.route_read("p", 5),
        None,
        "a delayed read of an older one"
    );
    assert_eq!(replay.route_read("p", 7), Some(at(3)));
}

#[test]
fn a_route_flapping_at_real_seq_advances_costs_one_marker_each() {
    let mut replay = ReadReplay::default();
    replay.route_read("p", 10);
    replay.sent("p", at(4));
    // A, then B, then A again, each a new publication.
    let sends: Vec<_> = [11, 12, 13]
        .into_iter()
        .filter_map(|seq| replay.route_read("p", seq))
        .collect();
    assert_eq!(sends, vec![at(4); 3]);
}

#[test]
fn unfriend_block_and_lock_forget_the_position() {
    let mut replay = ReadReplay::default();
    replay.sent("p", at(3));
    replay.forget("p");
    assert_eq!(
        replay.route_read("p", 1),
        None,
        "forgotten on unfriend or block"
    );

    // Identity A sent `p` a position; the lock clears every store before
    // identity B unlocks, so B's first read of `p`'s route sends nothing
    // of A's.
    let stores = FriendStores::default();
    stores.read_replay.lock().sent("p", at(8));
    stores.clear();
    assert_eq!(stores.read_replay.lock().route_read("p", 2), None);
    assert_eq!(stores.read_replay.lock().route_read("p", 3), None);
}
