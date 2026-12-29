use super::{Epoch, StreamPlace};

fn place(epoch: u64, seq: u64) -> StreamPlace {
    StreamPlace {
        epoch: Epoch::restored(epoch),
        seq,
    }
}

#[test]
fn a_stream_that_begins_again_comes_after_all_it_held() {
    assert!(place(5, 1) > place(4, 500));
    assert!(place(5, 2) > place(5, 1));
}

#[test]
fn an_epoch_is_later_than_the_last_whatever_the_clock_says() {
    let first = Epoch::begin(None, 1_000);
    assert_eq!(first.get(), 1_000);
    for now_ms in [2_000, 1_000, 0] {
        assert!(Epoch::begin(Some(first), now_ms) > first, "at {now_ms}");
    }
}

/// An author with no store begins at the start time, past what readers hold.
#[test]
fn an_author_who_lost_their_store_begins_a_later_epoch() {
    let held_by_readers = Epoch::begin(None, 1_000);
    assert!(Epoch::begin(None, 9_000) > held_by_readers);
}
