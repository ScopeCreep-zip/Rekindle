use super::raised_hands;
use crate::deps::OutboxItem;
use rekindle_codec::community::channel_record::{ChannelHandRaise, ChannelRecordEntry};
use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::id::PseudonymKey;

fn hand(author: u8, seq: u64, raised: bool) -> OutboxItem {
    OutboxItem {
        admission: None,
        author: PseudonymKey([author; 32]),
        stream_place: StreamPlace {
            epoch: Epoch::restored(1),
            seq,
        },
        time: rekindle_types::hybrid_time::HybridTime::default(),
        entry: ChannelRecordEntry::HandRaise(ChannelHandRaise { raised }),
    }
}

/// A member's latest raise or lower by stream place stands, wherever it
/// sits in the read.
#[test]
fn the_latest_hand_raise_per_member_stands() {
    let hands = raised_hands(&[
        hand(1, 2, false),
        hand(1, 1, true),
        hand(2, 1, false),
        hand(2, 3, true),
    ]);
    assert_eq!(hands, vec![hex::encode([2u8; 32])]);
}
