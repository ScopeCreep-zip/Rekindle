//! CHANNEL_NACK codec.
//!
//! Layout: reason_code (u32) | detail_len (u32) | delivery (u64) |
//! refused_seq (u64) | refused_class (u8) | refused_kind (u8) |
//! reserved (6) | detail (UTF-8).
//!
//! A NACK refuses one frame: `refused` names it by the session sequence
//! its sender sent it at and by its type. When the frame was a delivery
//! (`handlers::channel::deliveries`), `delivery` is its number, by which
//! its sender finds the message refused; zero for any other frame.
//!
//! The detail borrows (see `error`).

use crate::v4::codec::channel::error::Cause;
use crate::v4::codec::{decode_exact, write_detail_len, write_failure_code, CodecError, Detail};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NackPayload<'a> {
    pub reason_code: FailureCode,
    /// The refused delivery's number; `None` for a frame that is no
    /// delivery.
    pub delivery: Option<std::num::NonZeroU64>,
    /// The frame refused.
    pub refused: Cause,
    pub detail: Detail<'a>,
}

/// Append the NACK to `buf`.
pub fn encode(p: &NackPayload<'_>, buf: &mut Vec<u8>) {
    let detail = p.detail.as_str().as_bytes();
    buf.reserve(16 + Cause::LEN + 6 + detail.len());
    write_failure_code(buf, p.reason_code);
    write_detail_len(buf, p.detail);
    buf.extend_from_slice(&p.delivery.map_or(0, std::num::NonZeroU64::get).to_le_bytes());
    p.refused.write(buf);
    buf.extend_from_slice(&[0; 6]);
    buf.extend_from_slice(detail);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one NACK with a
/// detail a `Detail` carries.
pub fn decode(buf: &[u8]) -> Result<NackPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let reason_code = r.failure_code("reason_code")?;
        let detail_len = r.u32("detail_len")?;
        let delivery = std::num::NonZeroU64::new(r.u64("delivery")?);
        let (refused, _) = Cause::read(r)?;
        r.reserved("nack_reserved", 6)?;
        let detail = r.detail("detail", detail_len)?;
        Ok(NackPayload { reason_code, delivery, refused, detail })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::wire::frame_kind::{ChannelKind, DatagramKind, FrameType};

    #[test]
    fn a_nack_round_trips_naming_a_delivery_or_none() {
        let of_a_delivery = NackPayload {
            reason_code: FailureCode::RouteDenied,
            delivery: std::num::NonZeroU64::new(3),
            refused: Cause { session_seq: 41, frame: Some(FrameType::Datagram(DatagramKind::Request)) },
            detail: Detail::of("no route"),
        };
        let of_another_frame = NackPayload {
            delivery: None,
            refused: Cause { session_seq: 42, frame: Some(FrameType::Channel(ChannelKind::Subscribe)) },
            ..of_a_delivery
        };
        for nack in [of_a_delivery, of_another_frame] {
            let mut bytes = Vec::new();
            encode(&nack, &mut bytes);
            assert_eq!(decode(&bytes), Ok(nack));
        }
    }

    #[test]
    fn a_refused_frame_of_an_unnamed_type_keeps_its_sequence() {
        let nack = NackPayload {
            reason_code: FailureCode::FrameKindUnknown,
            delivery: None,
            refused: Cause { session_seq: 7, frame: Some(FrameType::Channel(ChannelKind::Ping)) },
            detail: Detail::default(),
        };
        let mut bytes = Vec::new();
        encode(&nack, &mut bytes);
        // A kind no version this end knows has.
        bytes[25] = 0x7F;
        assert_eq!(decode(&bytes).map(|nack| nack.refused), Ok(Cause { session_seq: 7, frame: None }));
        bytes[26] = 1;
        assert_eq!(decode(&bytes), Err(CodecError::ReservedNonZero { field: "nack_reserved" }));
    }
}
