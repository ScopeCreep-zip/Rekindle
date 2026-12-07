//! CHANNEL_ERROR codec.
//!
//! Layout: code (u32 failure code) | message_len (u32) | cause_seq (u64) |
//! cause_class (u8) | cause_kind (u8) | caused (u8: 0 or 1) | reserved (1)
//! | message (UTF-8).
//!
//! The cause names the frame the error is about, when it is about one: the
//! session sequence its sender sent it at and its type. With `caused` 0
//! the three cause fields are zero. A type this end has no name for (a
//! later version's) decodes as no type: the sequence still names the
//! frame.
//!
//! The message borrows: a decode points into the frame, an encode reads
//! the caller's text.

use crate::v4::codec::{decode_exact, write_detail_len, write_failure_code, CodecError, Detail, Reader};
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::FrameType;

/// The frame an error is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cause {
    /// The session sequence the frame's sender sent it at.
    pub session_seq: u64,
    /// What the frame was, when its receiver could tell.
    pub frame: Option<FrameType>,
}

impl Cause {
    /// A cause's bytes on the wire: session_seq (u64) | class (u8) |
    /// kind (u8).
    pub(crate) const LEN: usize = 10;

    /// Append the cause. A frame of no known type is written as class and
    /// kind zero.
    pub(crate) fn write(self, buf: &mut Vec<u8>) {
        buf.extend_from_slice(&self.session_seq.to_le_bytes());
        buf.extend_from_slice(&self.frame.map_or([0, 0], |frame| [frame.class() as u8, frame.kind_byte()]));
    }

    /// The cause read, and whether every byte of it was zero. A type this
    /// end has no name for reads as no type.
    ///
    /// # Errors
    ///
    /// `Truncated`.
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<(Self, bool), CodecError> {
        let session_seq = r.u64("cause_seq")?;
        let (class, kind) = (r.u8("cause_class")?, r.u8("cause_kind")?);
        let cause = Self { session_seq, frame: FrameType::parse(class, kind).ok() };
        Ok((cause, session_seq == 0 && class == 0 && kind == 0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrorPayload<'a> {
    pub code: FailureCode,
    pub cause: Option<Cause>,
    pub message: Detail<'a>,
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one ERROR: a message
/// no `Detail` carries, a `caused` byte other than 0 or 1, or cause fields
/// set where no cause is stated.
pub fn decode(data: &[u8]) -> Result<ErrorPayload<'_>, CodecError> {
    decode_exact(data, |r| {
        let code = r.failure_code("code")?;
        let len = r.u32("message_len")?;
        let (stated, unset) = Cause::read(r)?;
        let cause = match r.u8("caused")? {
            0 if unset => None,
            0 => return Err(CodecError::Invalid { field: "cause", value: stated.session_seq }),
            1 => Some(stated),
            other => return Err(CodecError::Invalid { field: "caused", value: u64::from(other) }),
        };
        r.reserved("error_reserved", 1)?;
        let message = r.detail("message", len)?;
        Ok(ErrorPayload { code, cause, message })
    })
}

/// Append the ERROR to `buf`.
pub fn encode(p: &ErrorPayload<'_>, buf: &mut Vec<u8>) {
    let message = p.message.as_str().as_bytes();
    buf.reserve(20 + message.len());
    write_failure_code(buf, p.code);
    write_detail_len(buf, p.message);
    // No cause is written as one of sequence zero and no type.
    p.cause.unwrap_or(Cause { session_seq: 0, frame: None }).write(buf);
    buf.extend_from_slice(&[u8::from(p.cause.is_some()), 0]);
    buf.extend_from_slice(message);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::wire::frame_kind::StreamKind;

    fn encoded(error: &ErrorPayload<'_>) -> Vec<u8> {
        let mut buf = Vec::new();
        encode(error, &mut buf);
        buf
    }

    #[test]
    fn an_error_round_trips_with_and_without_its_cause() {
        let about = Cause { session_seq: 77, frame: Some(FrameType::Stream(StreamKind::Payload)) };
        for cause in [None, Some(about), Some(Cause { session_seq: 0, frame: None })] {
            let error = ErrorPayload { code: FailureCode::BudgetExhausted, cause, message: Detail::of("why") };
            assert_eq!(decode(&encoded(&error)), Ok(error));
        }
    }

    #[test]
    fn a_cause_of_an_unnamed_frame_type_keeps_its_sequence_and_a_stray_one_is_refused() {
        let error = ErrorPayload {
            code: FailureCode::FrameMalformed,
            cause: Some(Cause { session_seq: 9, frame: Some(FrameType::Stream(StreamKind::Open)) }),
            message: Detail::default(),
        };
        let mut later = encoded(&error);
        // A kind no version this end knows has.
        later[17] = 0x7F;
        assert_eq!(decode(&later).map(|error| error.cause), Ok(Some(Cause { session_seq: 9, frame: None })));

        let mut stray = encoded(&ErrorPayload { cause: None, ..error });
        stray[8] = 1;
        assert!(matches!(decode(&stray), Err(CodecError::Invalid { field: "cause", .. })));
        let mut flag = encoded(&error);
        flag[18] = 2;
        assert_eq!(decode(&flag), Err(CodecError::Invalid { field: "caused", value: 2 }));
    }
}
