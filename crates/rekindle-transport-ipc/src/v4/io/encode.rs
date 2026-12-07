//! Outbound frame encoder — converts `OutboundFrame` into wire bytes.
//!
//! `FrameEncoder` is the ONLY module that constructs Envelope and Header
//! byte layouts for outbound traffic. No other module serializes wire bytes.
//!
//! Key material is held in a single `parking_lot::RwLock<EncoderState>`.
//! A packet takes its session sequence and its keys under one read of that
//! lock, and `install_next_epoch` takes the write lock: every sequence
//! below the first one taken after an installation is sealed under the old
//! epoch and every one from it on under the new. The epoch a packet names
//! is therefore monotonic in its sequence, which is what places a key
//! rotation at one packet for the decoder and the audit chain of both
//! ends. The lock is never held across an AEAD seal.
//!
//! Each epoch's use of its keys is counted against the cipher's
//! confidentiality budget ([`KEY_BUDGET_BLOCKS`]): `rekey_due` completes
//! when half of it is spent, so the session rotates before the rest is,
//! and `key_budget_spent` when all of it is, at which the session ends: no
//! key seals beyond its budget for want of a rotation.
//!
//! Nonce exhaustion calls std::process::abort() — uncatchable by rayon's
//! panic handler. AES-GCM nonce reuse is catastrophic and unrecoverable.

use std::ops::DerefMut;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::v4::audit::chain::LinkInput;
use crate::v4::codec::aead::{self, AeadAlgorithm, AeadError, FrameCipher};
use crate::v4::codec::envelope::{self, EnvelopeInfo};
use crate::v4::codec::header::{self, StreamHeaderInfo};
use crate::v4::crypto::keys::DirectionKeys;
use crate::v4::wire::constants::{AEAD_TAG_LEN, ENVELOPE_LEN, STREAM_HEADER_LEN, WIRE_VERSION};
use crate::v4::wire::envelope::flags as env_flags;
use crate::v4::wire::frame_class::FrameClass;
use crate::v4::wire::frame_kind::{FrameType, StreamKind};
use crate::v4::wire::lane::Lane;
use crate::v4::wire::outbound::{OutboundFrame, CLASS_AND_KIND_LEN, PLAIN_HEADROOM, STREAM_HEADROOM};

/// Safety margin: abort 2^20 (~1M) nonces before u64::MAX.
const NONCE_LIMIT: u64 = u64::MAX - (1 << 20);

/// How many cipher blocks one epoch's keys seal: the AES-GCM bound that
/// keeps an attacker's distinguishing advantage under 2^-60, the tightest
/// of the session's ciphers, applied to all of them. A packet costs its
/// plaintext's 16-byte blocks and two more.
pub const KEY_BUDGET_BLOCKS: u64 = 1 << 34;

/// A sealed packet and its place in the session.
pub struct EncodedFrame {
    pub session_seq: u64,
    /// The lane the packet travels on.
    pub lane: Lane,
    /// The packet's outbound audit link (`LinkInput::of_frame`).
    pub link: LinkInput,
    wire_bytes: Vec<u8>,
}

impl EncodedFrame {
    pub fn wire_bytes(&self) -> &[u8] { &self.wire_bytes }
    pub fn into_wire_bytes(self) -> Vec<u8> { self.wire_bytes }
    pub fn wire_len(&self) -> usize { self.wire_bytes.len() }
}

impl AsRef<[u8]> for EncodedFrame {
    fn as_ref(&self) -> &[u8] { &self.wire_bytes }
}

/// One direction's key material for one epoch. Built once and shared by
/// reference count with whatever seals or opens under it; never cloned,
/// never printed, wiped when its last holder drops it.
#[derive(zeroize::ZeroizeOnDrop)]
pub struct EpochKeys {
    pub(crate) envelope_key: [u8; 32],
    pub(crate) header_key: [u8; 32],
    #[zeroize(skip)]
    pub(crate) cipher: FrameCipher,
}

impl std::fmt::Debug for EpochKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "EpochKeys({:?}, ..)", self.cipher.algorithm())
    }
}

impl EpochKeys {
    /// One direction's key material under `algorithm`.
    ///
    /// # Errors
    ///
    /// `InitFailed` when the cipher's key cannot be set up.
    pub fn new(algorithm: AeadAlgorithm, keys: &DirectionKeys) -> Result<Self, AeadError> {
        Ok(Self {
            envelope_key: keys.envelope,
            header_key: keys.header,
            cipher: FrameCipher::new(algorithm, &keys.stream, keys.direction_id)?,
        })
    }
}

/// The encoder's keys and the epoch they are.
#[derive(Clone)]
struct EncoderState {
    epoch: u8,
    keys: Arc<EpochKeys>,
}

/// Outbound frame encoder.
pub struct FrameEncoder {
    state: parking_lot::RwLock<EncoderState>,
    session_seq: AtomicU64,
    /// Cipher blocks sealed under the current epoch's keys.
    epoch_blocks: AtomicU64,
    /// Woken once per epoch, when half its key budget is spent.
    rekey: tokio::sync::Notify,
    /// Woken once per epoch, when its whole key budget is spent.
    spent: tokio::sync::Notify,
}

impl FrameEncoder {
    /// An encoder sealing under `keys`, as epoch 0.
    #[must_use]
    pub fn new(keys: EpochKeys) -> Self {
        Self {
            state: parking_lot::RwLock::new(EncoderState { epoch: 0, keys: Arc::new(keys) }),
            session_seq: AtomicU64::new(0),
            epoch_blocks: AtomicU64::new(0),
            rekey: tokio::sync::Notify::new(),
            spent: tokio::sync::Notify::new(),
        }
    }

    /// Seal every later packet under `keys`, as the next epoch; the epoch
    /// it is.
    pub fn install_next_epoch(&self, keys: EpochKeys) -> u8 {
        let mut guard = self.state.write();
        guard.epoch ^= 1;
        guard.keys = Arc::new(keys);
        self.epoch_blocks.store(0, Ordering::Release);
        tracing::info!(epoch = guard.epoch, "FrameEncoder: epoch keys installed");
        guard.epoch
    }

    /// The sequence the next packet takes.
    pub fn current_session_seq(&self) -> u64 {
        self.session_seq.load(Ordering::Acquire)
    }

    /// Completes when the current epoch's keys have sealed half their
    /// budget: the session is due a key rotation.
    pub async fn rekey_due(&self) {
        self.rekey.notified().await;
    }

    /// Whether the current epoch's keys have sealed half their budget or
    /// more: a rotation is due, and stays due until one installs the next
    /// epoch.
    #[must_use]
    pub fn is_rekey_due(&self) -> bool {
        self.epoch_blocks.load(Ordering::Acquire) >= KEY_BUDGET_BLOCKS / 2
    }

    /// Completes when an epoch's keys have sealed their whole budget.
    /// Whoever it wakes looks again ([`Self::is_key_budget_spent`]): a
    /// rotation may have installed the next epoch meanwhile.
    pub async fn key_budget_spent(&self) {
        self.spent.notified().await;
    }

    /// Whether the current epoch's keys have sealed their whole budget.
    #[must_use]
    pub fn is_key_budget_spent(&self) -> bool {
        self.epoch_blocks.load(Ordering::Acquire) >= KEY_BUDGET_BLOCKS
    }

    /// The next packet's sequence and the keys it is sealed under, taken
    /// together; `plaintext_len` is charged to the epoch's key budget. The
    /// keys are shared, not copied: one reference count under the lock.
    fn sequence(&self, plaintext_len: usize) -> (u64, EncoderState) {
        let (seq, state) = {
            let guard = self.state.read();
            (self.session_seq.fetch_add(1, Ordering::Relaxed), guard.clone())
        };
        if seq >= NONCE_LIMIT {
            let _ = std::io::Write::write_fmt(
                &mut std::io::stderr(),
                format_args!(
                    "FATAL: nonce exhaustion at session_seq={seq} limit={NONCE_LIMIT} pid={}. AEAD nonce reuse. Aborting.\n",
                    std::process::id(),
                ),
            );
            std::process::abort();
        }
        let blocks = plaintext_len as u64 / 16 + 2;
        let before = self.epoch_blocks.fetch_add(blocks, Ordering::AcqRel);
        let half = KEY_BUDGET_BLOCKS / 2;
        if before < half && before + blocks >= half {
            tracing::info!(epoch = state.epoch, "FrameEncoder: half the key budget spent, rotation due");
            self.rekey.notify_one();
        }
        if before < KEY_BUDGET_BLOCKS && before + blocks >= KEY_BUDGET_BLOCKS {
            tracing::error!(epoch = state.epoch, "FrameEncoder: the epoch's key budget is spent");
            self.spent.notify_one();
        }
        (seq, state)
    }

    /// Seal `frame` into its packet. The frame's payload already lies in
    /// the packet's buffer (`wire::outbound::Payload`): what precedes it is
    /// written into the headroom, the plaintext is sealed where it lies and
    /// the tag appended. Nothing of the frame is copied.
    pub fn encode(&self, frame: OutboundFrame) -> EncodedFrame {
        let frame_type = frame.frame_type();
        match frame {
            OutboundFrame::Data { stream_id, kind, chunk_index, payload } => {
                let mut wire = payload.into_packet();
                let seal = self.stream_seal(stream_id, kind, chunk_index, wire.len() - STREAM_HEADROOM);
                let (session_seq, link) = (seal.session_seq, seal.seal(&mut wire));
                EncodedFrame { session_seq, lane: Lane::Data, link, wire_bytes: wire }
            }
            OutboundFrame::Channel { payload, .. }
            | OutboundFrame::Datagram { payload, .. }
            | OutboundFrame::Audit { payload, .. }
            | OutboundFrame::Handoff { payload, .. } => self.seal_plain(frame_type, payload.into_packet()),
        }
    }

    /// A frame without a stream header: its plaintext is its class and kind
    /// bytes, then the payload `wire` holds after `PLAIN_HEADROOM`.
    fn seal_plain(&self, frame: FrameType, mut wire: Vec<u8>) -> EncodedFrame {
        let plaintext_len = wire.len() - ENVELOPE_LEN;
        let (seq, state) = self.sequence(plaintext_len);
        let lane = frame.wire_lane();
        debug_assert_eq!(plaintext_len, CLASS_AND_KIND_LEN + wire.len() - PLAIN_HEADROOM);

        let info = EnvelopeInfo {
            wire_version: WIRE_VERSION,
            lane,
            flags: epoch_flag(state.epoch),
            body_len: u32::try_from(aead::non_data_body_len(plaintext_len)).expect("body exceeds u32"),
            session_seq: seq,
        };
        let envelope_bytes = envelope::build_envelope(&info, &state.keys.envelope_key);

        wire[..ENVELOPE_LEN].copy_from_slice(&envelope_bytes);
        wire[ENVELOPE_LEN] = frame.class() as u8;
        wire[ENVELOPE_LEN + 1] = frame.kind_byte();
        let tag = state.keys.cipher.seal_in_place(seq, &envelope_bytes, None, &mut wire[ENVELOPE_LEN..]);
        wire.extend_from_slice(&tag);

        tracing::trace!(session_seq = seq, ?lane, ?frame, wire_len = wire.len(), epoch = state.epoch, "seal_plain: sealed");
        let link = LinkInput::of_frame(&info, &envelope_bytes, &wire[ENVELOPE_LEN..]);
        EncodedFrame { session_seq: seq, lane, link, wire_bytes: wire }
    }

    /// Begin a stream packet of `payload_len` plaintext bytes: its sequence
    /// is taken and its envelope and header built now, in the caller's
    /// order; [`StreamSeal::seal`] finishes it, on any thread.
    pub fn stream_seal(&self, stream_id: u8, kind: StreamKind, chunk_index: u32, payload_len: usize) -> StreamSeal {
        let (seq, state) = self.sequence(payload_len);
        let header = header::build_header(
            &StreamHeaderInfo { frame_class: FrameClass::Stream, frame_kind: kind, stream_id, chunk_index, nonce: seq },
            &state.keys.header_key,
        );
        let info = EnvelopeInfo {
            wire_version: WIRE_VERSION,
            lane: Lane::Data,
            flags: epoch_flag(state.epoch),
            body_len: u32::try_from(aead::data_body_len(payload_len)).expect("body exceeds u32"),
            session_seq: seq,
        };
        let envelope = envelope::build_envelope(&info, &state.keys.envelope_key);
        StreamSeal { session_seq: seq, info, envelope, header, keys: state.keys }
    }
}

fn epoch_flag(epoch: u8) -> u16 {
    if epoch & 1 == 1 { env_flags::KEY_EPOCH } else { 0 }
}

/// A stream packet begun ([`FrameEncoder::stream_seal`]): its sequence,
/// envelope and header are fixed; its payload is yet to be sealed.
pub struct StreamSeal {
    pub session_seq: u64,
    info: EnvelopeInfo,
    envelope: [u8; ENVELOPE_LEN],
    header: [u8; STREAM_HEADER_LEN],
    keys: Arc<EpochKeys>,
}

impl StreamSeal {
    /// The packet's length on the wire for `payload_len` plaintext bytes.
    #[must_use]
    pub const fn wire_len(payload_len: usize) -> usize {
        STREAM_HEADROOM + payload_len + AEAD_TAG_LEN
    }

    /// Finish the packet in `wire`, which holds `STREAM_HEADROOM` bytes of
    /// room and then the plaintext this seal was begun for: the envelope
    /// and header are written into the room, the plaintext is sealed where
    /// it lies and the tag appended. The packet's audit link.
    ///
    /// `wire` is whatever the packet lies in: a small frame's own buffer,
    /// or a transfer chunk's pooled one, which has room for the tag and is
    /// not grown by it.
    ///
    /// # Panics
    ///
    /// When `wire` is not the room and the plaintext length the seal was
    /// begun for.
    pub fn seal<W>(self, wire: &mut W) -> LinkInput
    where
        W: DerefMut<Target = [u8]> + for<'tag> Extend<&'tag u8>,
    {
        assert_eq!(
            aead::data_body_len(wire.len().saturating_sub(STREAM_HEADROOM)),
            self.info.body_len as usize,
            "a stream packet is sealed with the payload length it was begun for"
        );
        wire[..ENVELOPE_LEN].copy_from_slice(&self.envelope);
        wire[ENVELOPE_LEN..STREAM_HEADROOM].copy_from_slice(&self.header);
        let tag = self.keys.cipher.seal_in_place(self.session_seq, &self.envelope, Some(&self.header), &mut wire[STREAM_HEADROOM..]);
        wire.extend(&tag);
        LinkInput::of_frame(&self.info, &self.envelope, &wire[ENVELOPE_LEN..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::crypto::keys::{DerivedKeys, EpochSecret};
    use crate::v4::wire::frame_kind::DatagramKind;
    use crate::v4::wire::outbound::Payload;

    fn keys(secret: u8) -> EpochKeys {
        let keys = DerivedKeys::derive(&EpochSecret::new([secret; 32]));
        EpochKeys::new(AeadAlgorithm::Aes256Gcm, &keys.dialler_to_listener()).unwrap()
    }

    fn notify() -> OutboundFrame {
        OutboundFrame::Datagram { kind: DatagramKind::Notify, payload: Payload::copy_of(b"payload") }
    }

    #[test]
    fn every_packet_after_an_installation_names_the_next_epoch() {
        let encoder = FrameEncoder::new(keys(1));
        let before = encoder.encode(notify());
        assert_eq!(encoder.install_next_epoch(keys(2)), 1);
        let after = encoder.encode(notify());
        let chunk = encoder.stream_seal(0, StreamKind::Payload, 0, 4);
        let mut wire = vec![0; STREAM_HEADROOM + 4];
        assert_eq!((before.link.key_epoch, after.link.key_epoch, chunk.seal(&mut wire).key_epoch), (0, 1, 1));
        assert_eq!((before.session_seq, after.session_seq), (0, 1));
        assert_eq!(wire.len(), StreamSeal::wire_len(4));
    }

    /// Whether `waited` completes when polled once.
    fn is_ready(waited: impl std::future::Future<Output = ()>) -> bool {
        use std::task::{Context, Waker};
        std::pin::pin!(waited).poll(&mut Context::from_waker(Waker::noop())).is_ready()
    }

    #[test]
    fn a_rotation_is_due_at_half_the_key_budget_and_the_budget_spent_at_all_of_it() {
        let encoder = FrameEncoder::new(keys(1));
        let half_in_bytes = usize::try_from(KEY_BUDGET_BLOCKS / 2 * 16).unwrap();
        let _ = encoder.sequence(half_in_bytes - 64);
        assert!(!encoder.is_rekey_due() && !is_ready(encoder.rekey_due()));
        let _ = encoder.sequence(64);
        assert!(encoder.is_rekey_due() && is_ready(encoder.rekey_due()));
        // Told once; due until the next epoch is installed.
        assert!(encoder.is_rekey_due() && !is_ready(encoder.rekey_due()));

        let _ = encoder.sequence(half_in_bytes - 160);
        assert!(!encoder.is_key_budget_spent() && !is_ready(encoder.key_budget_spent()));
        let _ = encoder.sequence(64);
        assert!(encoder.is_key_budget_spent() && is_ready(encoder.key_budget_spent()));

        // The next epoch starts a fresh budget.
        encoder.install_next_epoch(keys(2));
        let _ = encoder.sequence(64);
        assert!(!encoder.is_rekey_due() && !encoder.is_key_budget_spent() && !is_ready(encoder.rekey_due()));
    }
}
