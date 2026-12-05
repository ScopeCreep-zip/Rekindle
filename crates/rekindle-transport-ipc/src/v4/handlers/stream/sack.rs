//! STREAM_SACK handler — the peer holds the chunks of our outbound
//! transfer that its acknowledgement names: release the packets that
//! carried them.

use std::collections::HashMap;

use crate::v4::audit::retention::RetentionBuffer;
use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::sack as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::stream::sack::SackBitmap;

pub fn handle(
    sent_chunks: &mut HashMap<(u8, u32), u64>,
    retention: &mut RetentionBuffer,
    header: &StreamHeaderInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let sack = codec::decode(payload)?;
    let held_above = SackBitmap::new(sack.cumulative_through, sack.sack_bitmap);
    let through = sack.cumulative_through;
    sent_chunks.retain(|&(stream_id, chunk_index), session_seq| {
        let held = stream_id == header.stream_id && chunk_index <= through;
        if held {
            retention.remove(*session_seq);
        }
        !held
    });
    for chunk_index in held_above.acknowledged_chunks() {
        if let Some(session_seq) = sent_chunks.remove(&(header.stream_id, chunk_index)) {
            retention.remove(session_seq);
        }
    }
    Ok(())
}

/// Release every retained packet of our transfer on `stream_id`: the peer
/// holds all of it (STREAM_ACK), or will never take more of it
/// (STREAM_NACK).
pub fn release_stream(sent_chunks: &mut HashMap<(u8, u32), u64>, retention: &mut RetentionBuffer, stream_id: u8) {
    sent_chunks.retain(|&(stream, _), session_seq| {
        let ours = stream == stream_id;
        if ours {
            retention.remove(*session_seq);
        }
        !ours
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::audit::retention::{tests::packet, RetentionConfig};
    use crate::v4::codec::stream::sack::StreamSackPayload;
    use crate::v4::dispatch::test_helpers::test_stream_header;
    use crate::v4::io::lane_channels::BulkFrame;
    use crate::v4::wire::frame_kind::StreamKind;

    #[test]
    fn a_sack_releases_the_packets_of_every_chunk_it_names() {
        let mut retention = RetentionBuffer::new(RetentionConfig::default());
        let mut sent = HashMap::new();
        for chunk in 0..6u32 {
            let seq = u64::from(chunk) + 100;
            retention.retain(BulkFrame::Plain(packet(seq, 40)));
            sent.insert((0, chunk), seq);
        }
        let sack = StreamSackPayload {
            transfer_id: uuid::Uuid::from_u128(1),
            cumulative_through: 2,
            sack_bitmap: &[0b0000_0100], // chunk 5
        };
        let header = test_stream_header(StreamKind::Sack);
        let mut payload = Vec::new();
        codec::encode(&sack, &mut payload).unwrap();
        handle(&mut sent, &mut retention, &header, &payload).unwrap();
        let held: Vec<u64> = (100..106).filter(|seq| retention.get(*seq).is_some()).collect();
        assert_eq!(held, [103, 104]);
        assert_eq!(sent.len(), 2);
    }
}
