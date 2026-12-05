//! AUDIT_GAP handler — the peer names sequences of ours it has not
//! chained; answer with the packets we sent under them, from our
//! retention (`audit::retention`).

use crate::v4::audit::replay::replay_packets;
use crate::v4::audit::retention::RetentionBuffer;
use crate::v4::codec::audit::gap as gap_codec;
use crate::v4::codec::audit::replay as replay_codec;
use crate::v4::handlers::HandlerError;
use crate::v4::wire::frame_kind::AuditKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

pub fn handle(
    retention: &RetentionBuffer,
    outbound: &mut Vec<OutboundFrame>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let gap = gap_codec::decode(payload)?;
    // A gap naming a sequence no longer retained can never close: the
    // peer's chain cannot be completed.
    let packets = replay_packets(retention, &gap.missing)
        .map_err(|unfillable| HandlerError::GapUnfillable { missing: unfillable.missing_seqs.len() })?;
    // The retained packets are written once, from retention into the
    // REPLAY's own packet.
    let replay = replay_codec::AuditReplayPayload { gap_id: gap.gap_id, packets };
    let payload = Payload::try_write(|buf| replay_codec::encode(&replay, buf))?;
    outbound.push(OutboundFrame::Audit { kind: AuditKind::Replay, payload });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::audit::gap::MissingBitmap;
    use crate::v4::audit::retention::{tests::packet, RetentionConfig};
    use crate::v4::io::lane_channels::BulkFrame;

    fn gap(start: u64, end: u64) -> Vec<u8> {
        let gap = gap_codec::AuditGapPayload {
            gap_id: uuid::Uuid::from_u128(5),
            gap_detected_ns: 0,
            expected_chain_link: [0; 32],
            missing: MissingBitmap::all_missing(start, end).unwrap(),
        };
        let mut buf = Vec::new();
        gap_codec::encode(&gap, &mut buf);
        buf
    }

    fn retained(seqs: std::ops::Range<u64>) -> RetentionBuffer {
        let mut retention = RetentionBuffer::new(RetentionConfig::default());
        for seq in seqs {
            retention.retain(BulkFrame::Plain(packet(seq, 48)));
        }
        retention
    }

    #[test]
    fn a_gap_is_answered_with_our_retained_packets_in_order() {
        let retention = retained(0..10);
        let mut outbound = Vec::new();
        handle(&retention, &mut outbound, &gap(3, 5)).unwrap();
        let [OutboundFrame::Audit { kind: AuditKind::Replay, payload }] = outbound.as_slice() else {
            panic!("one REPLAY expected, {} frames queued", outbound.len());
        };
        let replay = replay_codec::decode(payload).unwrap();
        assert_eq!(replay.packets, [packet(3, 48), packet(4, 48), packet(5, 48)]);
    }

    #[test]
    fn a_gap_naming_a_released_packet_is_unfillable() {
        let mut retention = retained(0..10);
        retention.release_below(4);
        let mut outbound = Vec::new();
        let refused = handle(&retention, &mut outbound, &gap(3, 5));
        assert!(matches!(refused, Err(HandlerError::GapUnfillable { missing: 1 })), "{refused:?}");
        assert!(outbound.is_empty());
    }
}
