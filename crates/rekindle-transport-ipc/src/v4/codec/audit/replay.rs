//! AUDIT_REPLAY codec: retained wire packets answering an AUDIT_GAP.
//!
//! Layout: gap_id (16) | packet_count (u32) | packets_len (u32) | reserved
//! (8) | packets_len bytes of packets, each a whole wire packet (32-byte
//! envelope, then the body its envelope's body_len names).

use crate::v4::codec::{decode_exact, write_u32_len, CodecError};
use crate::v4::wire::constants::ENVELOPE_LEN;
use crate::v4::wire::envelope::offsets;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditReplayPayload<'a> {
    pub gap_id: uuid::Uuid,
    /// Whole wire packets, envelope and body, in the order replayed. They
    /// borrow: the sender's from its retention, the receiver's from the
    /// REPLAY's plaintext.
    pub packets: Vec<&'a [u8]>,
}

/// Append the REPLAY to `buf`.
///
/// # Errors
///
/// `TooLong` for more than `u32::MAX` packets or packet bytes.
pub fn encode(p: &AuditReplayPayload<'_>, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    let packets_len = p.packets.iter().map(|packet| packet.len()).sum::<usize>();
    buf.reserve(32 + packets_len);
    buf.extend_from_slice(p.gap_id.as_bytes());
    write_u32_len(buf, "packets", p.packets.len())?;
    write_u32_len(buf, "packets_len", packets_len)?;
    buf.extend_from_slice(&[0u8; 8]);
    for packet in &p.packets {
        buf.extend_from_slice(packet);
    }
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one REPLAY: packets
/// that do not split on their envelopes' body lengths, or a packet count
/// other than the one declared.
pub fn decode(buf: &[u8]) -> Result<AuditReplayPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let gap_id = r.uuid("gap_id")?;
        let declared = r.u32("packet_count")?;
        let packets_len = r.u32("packets_len")?;
        r.reserved("replay_reserved", 8)?;
        let packets = split(r.sized("packets", u64::from(packets_len))?)?;
        if u32::try_from(packets.len()).ok() != Some(declared) {
            return Err(CodecError::Invalid { field: "packet_count", value: u64::from(declared) });
        }
        Ok(AuditReplayPayload { gap_id, packets })
    })
}

/// Split concatenated packets on their envelopes' body lengths.
fn split(mut bytes: &[u8]) -> Result<Vec<&[u8]>, CodecError> {
    let mut packets = Vec::new();
    while !bytes.is_empty() {
        let truncated = |needed| CodecError::Truncated { field: "packet", needed, remaining: bytes.len() };
        let envelope = bytes.get(..ENVELOPE_LEN).ok_or_else(|| truncated(ENVELOPE_LEN))?;
        let body_len = u32::from_le_bytes(
            envelope[offsets::BODY_LEN..offsets::BODY_LEN + 4].try_into().expect("4 bytes"),
        );
        let len = usize::try_from(body_len)
            .ok()
            .and_then(|body| body.checked_add(ENVELOPE_LEN))
            .ok_or(CodecError::Invalid { field: "body_len", value: u64::from(body_len) })?;
        let packet = bytes.get(..len).ok_or_else(|| truncated(len))?;
        packets.push(packet);
        bytes = &bytes[len..];
    }
    Ok(packets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(body_len: u32, fill: u8) -> Vec<u8> {
        let mut packet = vec![fill; ENVELOPE_LEN + body_len as usize];
        packet[offsets::BODY_LEN..offsets::BODY_LEN + 4].copy_from_slice(&body_len.to_le_bytes());
        packet
    }

    fn encoded(replay: &AuditReplayPayload<'_>) -> Vec<u8> {
        let mut buf = Vec::new();
        encode(replay, &mut buf).expect("a small replay encodes");
        buf
    }

    #[test]
    fn a_replay_round_trips_its_packets() {
        let (first, second) = (packet(3, 7), packet(0, 8));
        let replay = AuditReplayPayload { gap_id: uuid::Uuid::from_bytes([1; 16]), packets: vec![&first, &second] };
        assert_eq!(decode(&encoded(&replay)), Ok(replay));
    }

    #[test]
    fn a_packet_running_past_the_replay_or_a_wrong_count_is_refused() {
        let only = packet(3, 7);
        let replay = AuditReplayPayload { gap_id: uuid::Uuid::from_bytes([1; 16]), packets: vec![&only] };
        let mut bytes = encoded(&replay);
        // The packet's envelope claims a body longer than the bytes replayed.
        bytes[32 + offsets::BODY_LEN] = 9;
        assert!(matches!(decode(&bytes), Err(CodecError::Truncated { field: "packet", .. })));
        let mut bytes = encoded(&replay);
        bytes[16] = 2;
        assert_eq!(decode(&bytes), Err(CodecError::Invalid { field: "packet_count", value: 2 }));
    }
}
