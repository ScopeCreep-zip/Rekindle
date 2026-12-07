//! Inbound frame decoder — EMAC → bounds → monotonicity → HeaderMAC → AEAD.
//!
//! `FrameDecoder` is the single type that verifies and decrypts inbound
//! frames. It holds up to 2 epoch key sets (current + previous during
//! rotation transition). The epoch bit in the envelope flags selects
//! which key set to use for EMAC verification and AEAD decryption.
//!
//! A body is opened in the buffer it was received into: the plaintext a
//! frame's handlers see is a view of that buffer, not a copy of it.
//!
//! Owned exclusively by the read task (single-threaded, &mut self).
//! No locking needed. It is the one holder of the inbound keys: the bulk
//! receiver's workers open under the keys it lends them
//! ([`FrameDecoder::keys_of`]).

use std::ops::Range;
use std::sync::Arc;

use bytes::Bytes;

use crate::v4::audit::replay_filter::ReplayFilter;
use crate::v4::codec::envelope::{self, EnvelopeInfo, EnvelopeError};
use crate::v4::codec::header::{self, StreamHeaderInfo};
use crate::v4::io::encode::EpochKeys;
use crate::v4::wire::constants::{ENVELOPE_LEN, STREAM_HEADER_LEN};
use crate::v4::wire::envelope::flags as env_flags;
use crate::v4::wire::lane::Lane;

/// Every possible failure from the inbound pipeline.
#[derive(Debug, Clone, Copy)]
pub enum DecodeError {
    EnvelopeMacFailed,
    WireVersionUnsupported(u8),
    LaneUnknown(u8),
    ReservedBitSet(u16),
    SequenceNonMonotonic { expected: u64, received: u64 },
    FrameTooLarge { lane: Lane, body_len: u32, max: u32 },
    FrameMalformed { lane: Lane, body_len: u32, min: u32 },
    HeaderMacFailed,
    AeadVerificationFailed,
    BodyTooShort { lane: Lane, body_len: usize },
    ReplayDetected { session_seq: u64 },
    /// Frame carries an epoch for which no keys are installed.
    /// This is a protocol violation or attack — fail-closed, never fallback.
    UnknownEpoch { epoch: u8 },
}

impl From<EnvelopeError> for DecodeError {
    fn from(e: EnvelopeError) -> Self {
        match e {
            EnvelopeError::MacFailed => Self::EnvelopeMacFailed,
            EnvelopeError::WireVersionUnsupported(v) => Self::WireVersionUnsupported(v),
            EnvelopeError::LaneUnknown(v) => Self::LaneUnknown(v),
            EnvelopeError::ReservedBitSet(f) => Self::ReservedBitSet(f),
            EnvelopeError::FrameTooLarge { lane, body_len, max } => {
                Self::FrameTooLarge { lane, body_len, max }
            }
            EnvelopeError::FrameMalformed { lane, body_len, min } => {
                Self::FrameMalformed { lane, body_len, min }
            }
        }
    }
}

/// A fully verified and decrypted inbound frame.
#[derive(Debug)]
pub struct DecodedFrame {
    pub envelope: EnvelopeInfo,
    pub header: Option<StreamHeaderInfo>,
    /// The frame's plaintext: a view of the buffer its body arrived in,
    /// which is scrubbed when the last view of it is let go
    /// ([`Scrubbed`]).
    pub plaintext: Bytes,
}

/// The buffer a frame's body arrived in and was opened in: scrubbed when
/// dropped, which is when the last holder of the frame's plaintext (a
/// handler, the application's router, whatever the application kept a
/// payload in) lets go of it. What a peer sends may be a secret, and is
/// not left in memory the allocator hands out again.
struct Scrubbed(Vec<u8>);

impl AsRef<[u8]> for Scrubbed {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for Scrubbed {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

/// Inbound frame verification and decryption.
///
/// Holds the keys of at most two epochs, by the epoch's low bit: the
/// current one and the one before it, for packets still in flight across a
/// rotation. Owned exclusively by the read task.
pub struct FrameDecoder {
    keys: [Option<Arc<EpochKeys>>; 2],
    current_epoch: u8,
    replay: ReplayFilter,
}

impl FrameDecoder {
    /// A decoder opening under `keys`, as epoch 0.
    #[must_use]
    pub fn new(keys: EpochKeys) -> Self {
        Self { keys: [Some(Arc::new(keys)), None], current_epoch: 0, replay: ReplayFilter::new() }
    }

    /// Install the keys of `epoch`, which the read task takes from the
    /// Control lane at a rotation (`io::epoch_gate`). The keys of the
    /// epoch before stay for packets still in flight; those of the one
    /// before that, which held this slot, are released.
    pub fn install_epoch_keys(&mut self, epoch: u8, keys: EpochKeys) {
        tracing::debug!(epoch, previous = self.current_epoch, "decoder: epoch keys installed");
        self.keys[usize::from(epoch & 1)] = Some(Arc::new(keys));
        self.current_epoch = epoch;
    }

    /// The keys of `epoch`, to open a packet of it elsewhere than here.
    ///
    /// # Errors
    ///
    /// `UnknownEpoch` when none are installed: the packet is refused, never
    /// opened under another epoch's keys.
    pub(crate) fn keys_of(&self, epoch: u8) -> Result<&Arc<EpochKeys>, DecodeError> {
        self.keys[usize::from(epoch & 1)].as_ref().ok_or_else(|| {
            tracing::error!(epoch, current = self.current_epoch, "decoder: no keys installed for the packet's epoch");
            DecodeError::UnknownEpoch { epoch }
        })
    }

    /// Verify a 32-byte Envelope. Selects the key set by the epoch bit
    /// in the flags field (read from plaintext, authenticated by EMAC).
    ///
    /// # Errors
    ///
    /// The envelope's refusal, or `ReplayDetected` for a sequence already
    /// taken.
    pub fn verify_envelope(&mut self, envelope_bytes: &[u8; ENVELOPE_LEN]) -> Result<EnvelopeInfo, DecodeError> {
        let info = self.authenticate_envelope(envelope_bytes)?;

        // Replay check — after EMAC, before body read or routing: the
        // envelope carries its own MAC, so the sequence marked here is
        // authenticated before the body is.
        if self.replay.check_and_accept(info.session_seq).is_err() {
            return Err(DecodeError::ReplayDetected { session_seq: info.session_seq });
        }
        Ok(info)
    }

    /// Authenticate a 32-byte envelope with the keys of the epoch it names.
    ///
    /// # Errors
    ///
    /// `UnknownEpoch` when no keys are installed for the envelope's epoch;
    /// the envelope's own refusal otherwise.
    fn authenticate_envelope(&self, envelope_bytes: &[u8; ENVELOPE_LEN]) -> Result<EnvelopeInfo, DecodeError> {
        // The epoch bit is read before the EMAC that authenticates it: an
        // attacker who flips it selects the other epoch's key, under which
        // the EMAC fails.
        let flag_bits = u16::from_le_bytes([
            envelope_bytes[crate::v4::wire::envelope::offsets::FLAGS],
            envelope_bytes[crate::v4::wire::envelope::offsets::FLAGS + 1],
        ]);
        let epoch = u8::from(flag_bits & env_flags::KEY_EPOCH != 0);
        let keys = self.keys_of(epoch)?;
        envelope::parse_envelope(envelope_bytes, &keys.envelope_key).map_err(|error| {
            tracing::error!(epoch, current = self.current_epoch, ?error, "envelope refused");
            error.into()
        })
    }

    /// Verify and decrypt `body` where it lies: the frame's stream header,
    /// if it has one, and where in `body` its plaintext now is.
    fn open(
        &self,
        envelope_bytes: &[u8; ENVELOPE_LEN],
        info: &EnvelopeInfo,
        body: &mut [u8],
    ) -> Result<(Option<StreamHeaderInfo>, Range<usize>), DecodeError> {
        let keys = self.keys_of(info.key_epoch())?;
        if info.lane != Lane::Data {
            let len = keys
                .cipher
                .open_in_place(info.session_seq, envelope_bytes, None, body)
                .map_err(|_| DecodeError::AeadVerificationFailed)?;
            return Ok((None, 0..len));
        }
        let (header_bytes, sealed) = body
            .split_first_chunk_mut::<STREAM_HEADER_LEN>()
            .ok_or(DecodeError::BodyTooShort { lane: Lane::Data, body_len: info.body_len as usize })?;
        let header = header::parse_header(header_bytes, &keys.header_key).map_err(|_| DecodeError::HeaderMacFailed)?;
        let len = keys
            .cipher
            .open_in_place(header.nonce, envelope_bytes, Some(&*header_bytes), sealed)
            .map_err(|_| DecodeError::AeadVerificationFailed)?;
        Ok((Some(header), STREAM_HEADER_LEN..STREAM_HEADER_LEN + len))
    }

    /// Verify and decrypt a frame body, of the packet whose envelope
    /// verified as `envelope_info`, in the buffer it was received into:
    /// the frame's plaintext is a view of `body`.
    ///
    /// # Errors
    ///
    /// The first check the body fails.
    pub fn decode_body(
        &self,
        envelope_bytes: &[u8; ENVELOPE_LEN],
        envelope_info: &EnvelopeInfo,
        body: Vec<u8>,
    ) -> Result<DecodedFrame, DecodeError> {
        // Its buffer's from here, whichever way this returns.
        let mut body = Scrubbed(body);
        let (header, plaintext) = self.open(envelope_bytes, envelope_info, &mut body.0)?;
        Ok(DecodedFrame { envelope: *envelope_info, header, plaintext: Bytes::from_owner(body).slice(plaintext) })
    }

    /// One-shot: verify envelope + decode body.
    ///
    /// # Errors
    ///
    /// The first check the packet fails.
    pub fn decode_packet(&mut self, envelope_bytes: &[u8; ENVELOPE_LEN], body: Vec<u8>) -> Result<DecodedFrame, DecodeError> {
        let info = self.verify_envelope(envelope_bytes)?;
        self.decode_body(envelope_bytes, &info, body)
    }
}
