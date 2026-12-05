//! AUDIT_REPLAY — the retained packets answering a peer's AUDIT_GAP, and
//! the verification of the packets a peer replays.
//!
//! A replayed packet is accepted only when it is valid and was asked for:
//! the read task, which alone holds the keys, verifies every one
//! ([`verified_links`]), and the inbound chain takes only the links of
//! sequences it is missing (`audit_reorder`).

use crate::v4::codec::audit::replay as codec;
use crate::v4::codec::CodecError;
use crate::v4::io::decode::{DecodeError, FrameDecoder};

use super::chain::LinkInput;
use super::gap::MissingBitmap;
use super::retention::RetentionBuffer;

/// Sequences a gap names that are no longer retained: the peer's gap
/// cannot be filled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unfillable {
    pub missing_seqs: Vec<u64>,
}

/// The retained packets of every sequence `missing` names, in order,
/// borrowed from `retention`.
///
/// # Errors
///
/// `Unfillable` naming every sequence no longer retained.
pub fn replay_packets<'r>(
    retention: &'r RetentionBuffer,
    missing: &MissingBitmap,
) -> Result<Vec<&'r [u8]>, Unfillable> {
    let mut packets = Vec::new();
    let mut unfillable = Vec::new();
    for seq in missing.missing_seqs() {
        match retention.get(seq) {
            Some(packet) => packets.push(packet),
            None => unfillable.push(seq),
        }
    }
    if unfillable.is_empty() {
        Ok(packets)
    } else {
        Err(Unfillable { missing_seqs: unfillable })
    }
}

/// Why an AUDIT_REPLAY's packets were not taken.
#[derive(Debug)]
pub enum ReplayRefused {
    /// The payload is not one REPLAY.
    Malformed(CodecError),
    /// The packet at `index` is not one the peer sent in this session.
    Unverified { index: usize, error: DecodeError },
}

impl std::fmt::Display for ReplayRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(error) => write!(f, "malformed replay: {error}"),
            Self::Unverified { index, error } => write!(f, "replayed packet {index} does not verify: {error:?}"),
        }
    }
}

/// The audit links of the packets the AUDIT_REPLAY `payload` carries, each
/// verified as the live path would have verified it
/// ([`FrameDecoder::verify_replayed`]).
///
/// # Errors
///
/// `ReplayRefused` at the first packet that does not verify: none of the
/// replay is taken.
pub fn verified_links(payload: &[u8], decoder: &FrameDecoder) -> Result<Vec<LinkInput>, ReplayRefused> {
    let replay = codec::decode(payload).map_err(ReplayRefused::Malformed)?;
    replay
        .packets
        .iter()
        .enumerate()
        .map(|(index, packet)| match decoder.verify_replayed(packet) {
            Ok((_, link)) => Ok(link),
            Err(error) => Err(ReplayRefused::Unverified { index, error }),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::FramePipeline;
    use crate::v4::crypto::keys::{DerivedKeys, EpochSecret};
    use crate::v4::wire::constants::ENVELOPE_LEN;
    use crate::v4::wire::frame_kind::{DatagramKind, StreamKind};
    use crate::v4::wire::outbound::{OutboundFrame, Payload};

    /// Packets one end sent, with the link each put in its outbound chain.
    fn sent(pipeline: &FramePipeline) -> Vec<(Vec<u8>, LinkInput)> {
        let frames = [
            OutboundFrame::Datagram { kind: DatagramKind::Notify, payload: Payload::copy_of(b"small") },
            OutboundFrame::Data {
                stream_id: 3,
                kind: StreamKind::Payload,
                chunk_index: 0,
                payload: Payload::copy_of(&[7; 300]),
            },
        ];
        frames
            .into_iter()
            .map(|frame| {
                let encoded = pipeline.encode(frame);
                let link = encoded.link;
                (encoded.into_wire_bytes(), link)
            })
            .collect()
    }

    fn pipeline(secret: u8) -> FramePipeline {
        FramePipeline::new(&DerivedKeys::derive(&EpochSecret::new([secret; 32])))
    }

    fn replay_of(packets: &[&[u8]]) -> Vec<u8> {
        let replay = codec::AuditReplayPayload { gap_id: uuid::Uuid::from_u128(1), packets: packets.to_vec() };
        let mut buf = Vec::new();
        codec::encode(&replay, &mut buf).expect("a small replay encodes");
        buf
    }

    #[test]
    fn replayed_packets_give_the_links_their_sender_chained() {
        let pipeline = pipeline(9);
        let sent = sent(&pipeline);
        let packets: Vec<&[u8]> = sent.iter().map(|(packet, _)| packet.as_slice()).collect();

        let links = verified_links(&replay_of(&packets), pipeline.decoder()).expect("authentic packets verify");
        assert_eq!(links, sent.iter().map(|(_, link)| *link).collect::<Vec<_>>());
    }

    #[test]
    fn a_replay_is_verified_again_after_its_packets_were_first_received() {
        // The replay filter refuses a sequence twice on the live path; a
        // replay carries sequences already seen there.
        let mut pipeline = pipeline(9);
        let sent = sent(&pipeline);
        for (packet, _) in &sent {
            pipeline.receive(packet).expect("the live path takes each packet once");
        }
        let packets: Vec<&[u8]> = sent.iter().map(|(packet, _)| packet.as_slice()).collect();
        assert!(verified_links(&replay_of(&packets), pipeline.decoder()).is_ok());
    }

    #[test]
    fn a_replay_with_one_altered_packet_is_refused_whole() {
        let pipeline = pipeline(9);
        let sent = sent(&pipeline);
        // One byte altered in turn: the envelope, the stream header, the
        // ciphertext, the tag.
        let last = sent[1].0.len() - 1;
        for at in [8, ENVELOPE_LEN + 4, ENVELOPE_LEN + 40, last] {
            let mut altered = sent[1].0.clone();
            altered[at] ^= 1;
            let refused = verified_links(&replay_of(&[&sent[0].0, &altered]), pipeline.decoder());
            assert!(matches!(refused, Err(ReplayRefused::Unverified { index: 1, .. })), "byte {at}: {refused:?}");
        }
    }

    #[test]
    fn packets_sealed_under_other_keys_are_refused() {
        let (ours, theirs) = (pipeline(9), pipeline(8));
        let sent = sent(&theirs);
        let refused = verified_links(&replay_of(&[&sent[0].0]), ours.decoder());
        assert!(matches!(refused, Err(ReplayRefused::Unverified { index: 0, .. })), "{refused:?}");
    }

    #[test]
    fn bytes_that_are_not_one_replay_are_refused() {
        let pipeline = pipeline(9);
        assert!(matches!(verified_links(&[0; 7], pipeline.decoder()), Err(ReplayRefused::Malformed(_))));
    }
}
