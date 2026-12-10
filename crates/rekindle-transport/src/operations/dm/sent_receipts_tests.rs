use rekindle_codec::capnp_codec::direct::{DirectBody, DmAck, ReadUpTo, MAX_DM_ACK_SEQS};

use super::{SentReceipts, SEQS_KEPT};

fn ack(seqs: &[u64]) -> DirectBody {
    DirectBody::DmAck(DmAck {
        stream_seqs: seqs.to_vec(),
        through: 0,
    })
}

fn read(stream_seq: u64) -> DirectBody {
    DirectBody::ReadUpTo(ReadUpTo { stream_seq })
}

#[test]
fn the_same_route_published_again_takes_nothing() {
    let mut sent = SentReceipts::default();
    sent.record("p", b"a", &read(3));
    assert!(sent.take_superseded("p", b"a").is_none());
    let taken = sent
        .take_superseded("p", b"b")
        .expect("a new route takes them");
    assert_eq!(taken.read_up_to, Some(3));
    assert!(
        sent.take_superseded("p", b"c").is_none(),
        "taken once: a later route change sends nothing again"
    );
}

#[test]
fn only_the_receipts_sent_into_the_current_route_are_kept() {
    let mut sent = SentReceipts::default();
    sent.record("p", b"a", &read(5));
    sent.record("p", b"a", &ack(&[1, 2]));
    sent.record("p", b"b", &ack(&[3]));
    let taken = sent.take_superseded("p", b"c").unwrap();
    assert_eq!(taken.route, b"b");
    assert_eq!(taken.read_up_to, None, "the marker went into route a");
    assert_eq!(taken.acked, Some([3].into()));
}

#[test]
fn the_newest_read_marker_is_kept() {
    let mut sent = SentReceipts::default();
    sent.record("p", b"a", &read(9));
    sent.record("p", b"a", &read(4));
    assert_eq!(sent.take_superseded("p", b"b").unwrap().read_up_to, Some(9));
}

#[test]
fn a_cursor_only_ack_is_kept_as_an_ack_owed() {
    let mut sent = SentReceipts::default();
    sent.record("p", b"a", &ack(&[]));
    assert_eq!(
        sent.take_superseded("p", b"b").unwrap().acked,
        Some(std::collections::BTreeSet::default())
    );
}

#[test]
fn acknowledged_seqs_are_bounded_to_the_newest() {
    let mut sent = SentReceipts::default();
    let total = u64::try_from(SEQS_KEPT + MAX_DM_ACK_SEQS).unwrap();
    for seq in 0..total {
        sent.record("p", b"a", &ack(&[seq]));
    }
    let seqs = sent.take_superseded("p", b"b").unwrap().acked.unwrap();
    assert_eq!(seqs.len(), SEQS_KEPT);
    assert_eq!(
        seqs.first().copied(),
        Some(total - u64::try_from(SEQS_KEPT).unwrap())
    );
}

#[test]
fn peers_are_kept_apart() {
    let mut sent = SentReceipts::default();
    sent.record("p", b"a", &read(1));
    sent.record("q", b"a", &read(2));
    assert_eq!(sent.take_superseded("q", b"b").unwrap().read_up_to, Some(2));
    assert_eq!(sent.take_superseded("p", b"b").unwrap().read_up_to, Some(1));
}
