//! Outbound streaming send — tier-aware frame dispatch.
//!
//! `StreamingSender` wraps a SharedArena, sidechannel, and outbound channel.
//! Routes frames to the optimal transport tier:
//! - Inline: returns `UseInline` — caller uses BulkSender or datagram
//! - SharedMem: acquires slot, writes payload, publishes, sends SharedMemRef
//! - DmaBuf: sends dmabuf fd via sidechannel, sends DmaBufRef metadata via control channel

use std::os::unix::io::BorrowedFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::v4::config::SessionConfig;
use crate::v4::wire::outbound::{OutboundFrame, OutboundRoom, OutboundSender, Payload, SendFrameError};
use crate::v4::wire::frame_kind::HandoffKind;
use crate::v4::wire::lane::Lane;

use super::dmabuf::DmaBufRef;
use super::shared_arena::{ArenaError, SharedArena, SlotGuard};
use super::sidechannel::{SideChannel, SideChannelError};
use super::tier;
use super::{SharedMemRef, SlotRelease, TransferTier};

/// An arena this end writes and has offered to the peer. The peer imports
/// it at its ArenaSetup and answers ArenaAck; an arena the peer refused
/// carries nothing.
#[derive(Clone)]
pub struct OfferedArena {
    arena: Arc<SharedArena>,
    refused: Arc<AtomicBool>,
    /// Raised whenever a writer waiting for a slot should look again: a
    /// slot was returned, or the arena refused.
    changed: Arc<tokio::sync::Notify>,
}

/// Why an arena was not offered: the session streams inline.
#[derive(Debug)]
pub enum OfferError {
    /// The arena could not be made.
    Create(ArenaError),
    /// Its descriptors could not be queued for the peer.
    Queue(SideChannelError),
}

impl std::fmt::Display for OfferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Create(error) => write!(f, "arena not created: {error}"),
            Self::Queue(error) => write!(f, "arena descriptors not queued: {error}"),
        }
    }
}

impl std::error::Error for OfferError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Create(error) => Some(error),
            Self::Queue(error) => Some(error),
        }
    }
}

impl OfferedArena {
    /// Offer `arena`. Its pages are made resident from here, off the
    /// calling task: the offer does not wait for them.
    #[must_use]
    pub fn new(arena: SharedArena) -> Self {
        let arena = Arc::new(arena);
        arena.make_resident_off_executor();
        Self { arena, refused: Arc::new(AtomicBool::new(false)), changed: Arc::new(tokio::sync::Notify::new()) }
    }

    /// Make the arena this end writes, as `config` shapes it, and queue
    /// its descriptors on `sidechannel` for the peer: the one way either
    /// end of a session offers an arena. Its ArenaSetup follows once the
    /// connection can send ([`Self::setup`]).
    ///
    /// # Errors
    ///
    /// Why not; the session then streams inline.
    pub fn offer(config: &SessionConfig, sidechannel: &SideChannel) -> std::result::Result<Self, OfferError> {
        let arena = SharedArena::create(config.arena_slot_size, config.arena_slot_count, config.arena_integrity_check)
            .map_err(OfferError::Create)?;
        sidechannel.send_arena_fds(arena.arena_fd(), arena.states_fd()).map_err(OfferError::Queue)?;
        Ok(Self::new(arena))
    }

    #[must_use]
    pub fn arena(&self) -> &SharedArena {
        &self.arena
    }

    /// The peer refused the arena (ArenaAck): nothing more is written to
    /// it.
    pub fn refuse(&self) {
        self.refused.store(true, Ordering::Release);
        self.changed.notify_waiters();
    }

    /// The peer is done with the slot `release` names (SlotRelease): it is
    /// free for the next frame. Whether the slot was in flight under that
    /// generation; a release that names no such slot changes nothing.
    pub fn return_slot(&self, release: SlotRelease) -> bool {
        let returned = self.arena.return_slot(release);
        if returned {
            self.changed.notify_waiters();
        }
        returned
    }

    /// The peer is gone: every slot it held is free.
    pub fn reclaim_all_inflight(&self) {
        self.arena.reclaim_all_inflight();
        self.changed.notify_waiters();
    }

    #[must_use]
    pub fn is_refused(&self) -> bool {
        self.refused.load(Ordering::Acquire)
    }

    /// The ArenaSetup announcing the arena to the peer, sent once its fds
    /// have crossed the sidechannel. `None` for an arena whose slot size or
    /// count the frame cannot carry.
    #[must_use]
    pub fn setup(&self) -> Option<OutboundFrame> {
        use crate::v4::codec::streaming::arena_setup as codec;
        let setup = codec::ArenaSetupPayload {
            slot_size: u32::try_from(self.arena.slot_size()).ok()?,
            slot_count: u16::try_from(self.arena.slot_count()).ok()?,
            integrity: u8::from(self.arena.integrity_check()),
        };
        Some(OutboundFrame::Handoff {
            kind: HandoffKind::ArenaSetup,
            payload: Payload::write(|buf| codec::encode(setup, buf)),
        })
    }
}

/// Module-level Result alias for streaming send operations.
pub type Result<T> = std::result::Result<T, StreamingSendError>;

/// Errors from streaming send.
#[derive(Debug)]
pub enum StreamingSendError {
    /// All arena slots busy — caller should drop frame or backpressure.
    AllSlotsBusy,
    /// The session's outbound queue has no room for the frame that
    /// describes this one to the peer; nothing was written or passed.
    /// The caller drops the frame or holds back, as for a busy arena.
    OutboundFull,
    /// Outbound channel closed — connection dead.
    ChannelClosed,
    /// Payload exceeds arena slot size.
    PayloadTooLarge { payload_len: usize, slot_size: usize },
    /// Sidechannel fd send failed.
    SideChannelFailed(SideChannelError),
    /// No sidechannel available — SHARED_ARENA not negotiated or sidechannel not established.
    NoSideChannel,
}

impl std::fmt::Display for StreamingSendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AllSlotsBusy => write!(f, "all arena slots busy"),
            Self::OutboundFull => write!(f, "the session's outbound queue is full"),
            Self::ChannelClosed => write!(f, "outbound channel closed"),
            Self::PayloadTooLarge { payload_len, slot_size } => {
                write!(f, "payload {payload_len} exceeds slot size {slot_size}")
            }
            Self::SideChannelFailed(e) => write!(f, "sidechannel fd send failed: {e}"),
            Self::NoSideChannel => write!(f, "no sidechannel available — SHARED_ARENA not negotiated"),
        }
    }
}

impl std::error::Error for StreamingSendError {}

impl From<SendFrameError> for StreamingSendError {
    fn from(error: SendFrameError) -> Self {
        match error {
            // A description never exceeds its lane: it is a few fixed
            // fields. Were it to, nothing more could be sent of it either.
            SendFrameError::Full | SendFrameError::TooLarge { .. } => Self::OutboundFull,
            SendFrameError::Closed => Self::ChannelClosed,
        }
    }
}

/// Result of a streaming send.
#[must_use]
#[derive(Debug)]
pub enum StreamingSendResult {
    /// Payload ≤ 64 KiB or no arena — caller should use BulkSender or inline datagram.
    UseInline,
    /// Payload written to arena slot and SharedMemRef sent over the control channel.
    SentViaArena(SharedMemRef),
    /// DMA-BUF fd sent via sidechannel and DmaBufRef metadata sent over the control channel.
    SentViaDmaBuf,
}

/// Tier-aware outbound streaming sender.
///
/// Owned per-connection. The capture daemon calls `send_frame` for CPU-accessible
/// payloads and `send_dmabuf` for GPU buffer references. The sender selects the
/// optimal tier and dispatches.
///
/// `send_frame` takes `&self` — all mutation goes through SharedArena's
/// AtomicU64 CAS (interior mutability via atomics, lock-free).
#[derive(Clone)]
pub struct StreamingSender {
    arena: Option<OfferedArena>,
    arena_id: u8,
    /// SEQPACKET sidechannel for DMA-BUF fd passing.
    /// Shared with the arena setup path. None if no sidechannel was negotiated.
    sidechannel: Option<Arc<SideChannel>>,
    outbound_tx: OutboundSender,
}

impl StreamingSender {
    /// The sender of a session that offered `offered`, the first arena of
    /// this end's (the peer knows it as arena 0): announces it to the peer
    /// (ArenaSetup) on `outbound_tx`, the session's own queue, before
    /// anything can be written to it, and returns the sender that writes
    /// it. The one way either end of a session begins streaming.
    ///
    /// An arena whose announcement is not queued is refused here and
    /// carries nothing: the session streams inline.
    #[must_use]
    pub fn announcing(offered: OfferedArena, sidechannel: Option<Arc<SideChannel>>, outbound_tx: OutboundSender) -> Self {
        let queued = offered.setup().map(|setup| outbound_tx.send(setup));
        if !matches!(queued, Some(Ok(()))) {
            tracing::warn!(?queued, "arena: ArenaSetup not sent, streaming inline");
            offered.refuse();
        }
        Self { arena: Some(offered), arena_id: 0, sidechannel, outbound_tx }
    }

    /// The arena frames go to, unless the peer refused it.
    fn usable_arena(&self) -> Option<&SharedArena> {
        self.arena.as_ref().filter(|offered| !offered.is_refused()).map(OfferedArena::arena)
    }

    /// Whether an arena the peer has not refused is available.
    pub fn has_arena(&self) -> bool {
        self.usable_arena().is_some()
    }

    /// Whether the sidechannel is available for DMA-BUF fd passing.
    pub fn has_sidechannel(&self) -> bool {
        self.sidechannel.is_some()
    }

    /// Send a CPU-accessible payload via the optimal tier.
    ///
    /// For GPU buffers, use `send_dmabuf` instead — it sends the fd via
    /// sidechannel without touching the payload bytes.
    ///
    /// Returns `UseInline` if the payload should be sent via BulkSender
    /// or inline datagram. Returns `SentViaArena` if the payload was
    /// written to an arena slot and SharedMemRef was sent.
    ///
    /// Never waits: with every slot held by the peer it is
    /// `AllSlotsBusy`, and with no room in the session's outbound queue
    /// `OutboundFull`, and the caller drops the frame, as a live source
    /// does ([`Self::send_frame_when_free`] to wait instead).
    pub fn send_frame(&self, payload: &[u8]) -> Result<StreamingSendResult> {
        let Some(arena) = self.arena_for(payload)? else {
            return Ok(StreamingSendResult::UseInline);
        };
        // Room for the slot's description first: a slot published and
        // never described is held by a peer that does not know of it.
        let room = self.outbound_tx.try_reserve(Lane::Handoff)?;
        let slot = arena.try_acquire().ok_or(StreamingSendError::AllSlotsBusy)?;
        self.publish(arena, slot, room, payload)
    }

    /// [`Self::send_frame`], waiting for a slot the peer returns and for
    /// room in the session's outbound queue instead of refusing: for a
    /// sender that would rather be held back than drop a frame.
    ///
    /// # Errors
    ///
    /// As [`Self::send_frame`], less `AllSlotsBusy` and `OutboundFull`.
    pub async fn send_frame_when_free(&self, payload: &[u8]) -> Result<StreamingSendResult> {
        let slot = loop {
            // Registered before the look: a slot returned between the
            // look and the wait is not missed.
            let changed = self.arena.as_ref().map(|offered| Arc::clone(&offered.changed));
            let Some(changed) = changed else { return Ok(StreamingSendResult::UseInline) };
            let changed = changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();

            let Some(arena) = self.arena_for(payload)? else {
                return Ok(StreamingSendResult::UseInline);
            };
            match arena.try_acquire() {
                Some(slot) => break slot,
                None => changed.await,
            }
        };
        // The slot is held, not yet published: dropped, it is free again,
        // so waiting for room here loses nothing.
        let room = self.outbound_tx.reserve(Lane::Handoff).await?;
        // Refused while this waited: the slot goes back unpublished.
        let Some(arena) = self.usable_arena() else {
            return Ok(StreamingSendResult::UseInline);
        };
        self.publish(arena, slot, room, payload)
    }

    /// The arena `payload` goes to: `None` when it goes inline (no arena
    /// the peer accepts, or a payload below the arena's tier).
    ///
    /// # Errors
    ///
    /// `PayloadTooLarge` for a payload no slot holds.
    fn arena_for(&self, payload: &[u8]) -> Result<Option<&SharedArena>> {
        let Some(arena) = self.usable_arena() else { return Ok(None) };
        match tier::select_tier(payload.len(), Some(arena), false) {
            TransferTier::Inline => Ok(None),
            TransferTier::SharedMem if payload.len() > arena.slot_size() => {
                Err(StreamingSendError::PayloadTooLarge { payload_len: payload.len(), slot_size: arena.slot_size() })
            }
            TransferTier::SharedMem => Ok(Some(arena)),
            // select_tier with has_dmabuf_fd=false never returns DmaBuf
            TransferTier::DmaBuf => unreachable!("select_tier(has_dmabuf_fd=false) cannot return DmaBuf"),
        }
    }

    /// Write `payload` to `slot`, publish it, and queue its description
    /// in `room`.
    fn publish(
        &self,
        arena: &SharedArena,
        mut slot: SlotGuard<'_>,
        room: OutboundRoom<'_>,
        payload: &[u8],
    ) -> Result<StreamingSendResult> {
        slot.write_from_slice(payload);
        let shmref = slot.release(self.arena_id, payload.len());
        // Whether the description carries a digest is the arena's own
        // setting, which the peer was told at its setup.
        let integrity = arena.integrity_check();
        let written = OutboundFrame::Handoff {
            kind: HandoffKind::ArenaWrite,
            payload: Payload::write(|buf| {
                crate::v4::codec::streaming::arena_write::encode(&shmref, buf, integrity);
            }),
        };
        room.send(written)?;
        Ok(StreamingSendResult::SentViaArena(shmref))
    }

    /// Send a DMA-BUF reference for GPU-to-GPU transfer (Tier 3).
    ///
    /// The dmabuf fd is sent via the SEQPACKET sidechannel (SCM_RIGHTS).
    /// The DmaBufRef metadata is sent via the Handoff lane (encrypted control channel).
    /// The receiver imports the fd into their GPU context — zero CPU copy.
    ///
    /// `dmabuf_fd`: the DMA-BUF fd exported by the GPU driver.
    /// `fence_fd`: optional sync_file fd for explicit GPU fence synchronization.
    ///   Pass None for implicit sync (DRM driver handles it).
    /// `metadata`: frame dimensions, pixel format, plane layout.
    ///
    /// Never waits, as [`Self::send_frame`] does not.
    pub fn send_dmabuf(
        &self,
        dmabuf_fd: BorrowedFd<'_>,
        fence_fd: Option<BorrowedFd<'_>>,
        metadata: &DmaBufRef,
    ) -> Result<StreamingSendResult> {
        let sc = self.sidechannel.as_ref()
            .ok_or(StreamingSendError::NoSideChannel)?;

        // Room for the description first: descriptors passed and never
        // described are held by a peer that cannot place them.
        let room = self.outbound_tx.try_reserve(Lane::Handoff)?;

        // The descriptors are queued on the sidechannel before the
        // description is sent, as one message naming the buffer: queued
        // whole or not at all, so a failure here leaves the receiver
        // nothing it was not told of.
        sc.send_buffer_fds(metadata.payload_id, dmabuf_fd, fence_fd).map_err(StreamingSendError::SideChannelFailed)?;

        // Send DmaBufRef metadata via Handoff lane (encrypted control channel)
        let description = OutboundFrame::Handoff {
            kind: HandoffKind::DmaBufRef,
            payload: Payload::write(|buf| crate::v4::codec::streaming::dmabuf_ref::encode(metadata, buf)),
        };
        room.send(description)?;

        Ok(StreamingSendResult::SentViaDmaBuf)
    }
}
