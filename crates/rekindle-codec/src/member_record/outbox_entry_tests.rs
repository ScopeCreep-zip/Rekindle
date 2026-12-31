use rekindle_secrets::ed25519_dalek::SigningKey;
use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::governance::{OpHash, OpRef};
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::id::PseudonymKey;

use super::{decode_outbox_entry, ChainPosition, OutboxEntry};
use crate::capnp_codec::{bounds, pack, unpack_bounded};
use crate::community::channel_record::{ChannelDelete, ChannelMessage, ChannelRecordEntry};
use crate::member_record_capnp::outbox_entry;

const PLACE: StreamPlace = StreamPlace {
    epoch: Epoch::restored(7),
    seq: 9,
};

fn entry(prev: Option<[u8; 32]>) -> OutboxEntry {
    OutboxEntry {
        governance_cut: Vec::new(),
        prev,
        channel_tag: [5; 16],
        stream_place: PLACE,
        generation: 2,
        time: HybridTime {
            wall_ms: 1_700_000_000_000,
            tick: 6,
        },
        entry: ChannelRecordEntry::Delete(ChannelDelete {
            message_id: "msg_1".into(),
        }),
    }
}

const AT: ChainPosition<'static> = ChainPosition {
    anchor: "VLD0:anchor",
    chain_seq: 4,
};

#[test]
fn an_entry_round_trips_under_its_author_and_position() {
    let author = SigningKey::from_bytes(&[3; 32]);
    let public = author.verifying_key().to_bytes();
    let bytes = entry(Some([1; 32])).encode(AT, &author).unwrap();
    let back = decode_outbox_entry(&bytes, AT, &public).unwrap();
    assert_eq!(back.prev, Some([1; 32]));
    assert_eq!((back.stream_place, back.generation), (PLACE, 2));
    assert_eq!(back.time, entry(None).time);
    assert!(matches!(back.entry, ChannelRecordEntry::Delete(_)));
    let first = entry(None).encode(AT, &author).unwrap();
    assert_eq!(decode_outbox_entry(&first, AT, &public).unwrap().prev, None);
}

/// Another chain seq, anchor or author does not verify.
#[test]
fn an_entry_is_bound_to_its_chain_position_and_author() {
    let author = SigningKey::from_bytes(&[3; 32]);
    let public = author.verifying_key().to_bytes();
    let bytes = entry(None).encode(AT, &author).unwrap();
    let moved = ChainPosition { chain_seq: 5, ..AT };
    assert!(decode_outbox_entry(&bytes, moved, &public).is_err());
    let other = ChainPosition {
        anchor: "VLD0:other",
        ..AT
    };
    assert!(decode_outbox_entry(&bytes, other, &public).is_err());
    let stranger = SigningKey::from_bytes(&[4; 32]).verifying_key().to_bytes();
    assert!(decode_outbox_entry(&bytes, AT, &stranger).is_err());
}

/// The time and the stream place order the conversation and say what was
/// read, so nobody but the author sets them.
#[test]
fn changing_the_time_or_the_place_breaks_the_outbox_signature() {
    let author = SigningKey::from_bytes(&[3; 32]);
    let public = author.verifying_key().to_bytes();
    let signed = entry(None).encode(AT, &author).unwrap();
    let alter = |change: fn(&mut outbox_entry::Builder<'_>)| {
        let packed = unpack_bounded(&signed, bounds::OUTBOX_ENTRY_BOUND).unwrap();
        let root = packed.get_root::<outbox_entry::Reader<'_>>().unwrap();
        let mut altered = capnp::message::Builder::new_default();
        altered.set_root(root).unwrap();
        change(&mut altered.get_root::<outbox_entry::Builder<'_>>().unwrap());
        decode_outbox_entry(&pack(&altered).unwrap(), AT, &public)
    };
    assert!(alter(|_| {}).is_ok());
    assert!(alter(|b| b.set_wall_ms(1)).is_err());
    assert!(alter(|b| b.set_tick(1)).is_err());
    assert!(alter(|b| b.set_stream_epoch(8)).is_err());
    assert!(alter(|b| b.set_stream_seq(8)).is_err());
}

#[test]
fn changing_a_governance_head_breaks_the_outbox_signature() {
    let author = SigningKey::from_bytes(&[3; 32]);
    let public = author.verifying_key().to_bytes();
    let mut original = entry(None);
    original.governance_cut.push(OpRef {
        op_hash: OpHash([12; 32]),
        author: PseudonymKey(public),
        author_record: "VLD0:fixture".into(),
        author_seq: 1,
        device_key: public,
    });
    assert!(original.encode(AT, &author).is_err(), "a delete has no cut");
    original.entry = ChannelRecordEntry::Message(ChannelMessage {
        sender_pseudonym: hex::encode(public),
        ciphertext: vec![1, 2, 3],
        mek_generation: 2,
        reply_to: None,
        revives: None,
        message_id: Some("msg_1".into()),
        attachment: None,
        flags: 0,
        mentioned_pseudonyms: Vec::new(),
        mentioned_roles: Vec::new(),
    });
    let signed = original.encode(AT, &author).unwrap();
    let decoded = decode_outbox_entry(&signed, AT, &public).unwrap();
    assert_eq!(decoded.governance_cut, original.governance_cut);

    let packed = unpack_bounded(&signed, bounds::OUTBOX_ENTRY_BOUND).unwrap();
    let root = packed.get_root::<outbox_entry::Reader<'_>>().unwrap();
    let mut altered = capnp::message::Builder::new_default();
    altered.set_root(root).unwrap();
    altered.get_root::<outbox_entry::Builder<'_>>().unwrap()
        .get_governance_cut().unwrap().get(0).set_author_seq(2);
    let altered = pack(&altered).unwrap();
    assert!(decode_outbox_entry(&altered, AT, &public).is_err());
}
