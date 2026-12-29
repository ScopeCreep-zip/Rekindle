use super::HistoryPlace;
use crate::epoch::{Epoch, StreamPlace};
use crate::hybrid_time::HybridTime;

/// A place whose author's part is `(epoch, seq)`.
fn place(
    wall_ms: u64,
    tick: u32,
    author: &str,
    stream: Option<(u64, u64)>,
    row: i64,
) -> HistoryPlace {
    HistoryPlace {
        time: HybridTime { wall_ms, tick },
        author: author.into(),
        stream_place: stream.map(|(epoch, seq)| StreamPlace {
            epoch: Epoch::restored(epoch),
            seq,
        }),
        row,
    }
}

#[test]
fn the_time_comes_first_then_the_author_then_their_stream_then_the_row() {
    let ordered = [
        place(1, 0, "z", Some((9, 9)), 9),
        place(2, 0, "z", Some((9, 9)), 9),
        place(2, 1, "a", None, 1),
        place(2, 1, "a", None, 2),
        place(2, 1, "a", Some((1, 1)), 0),
        place(2, 1, "a", Some((1, 500)), 0),
        place(2, 1, "a", Some((2, 1)), 0),
        place(2, 1, "b", None, 0),
    ];
    assert!(ordered.windows(2).all(|pair| pair[0] < pair[1]));
}
