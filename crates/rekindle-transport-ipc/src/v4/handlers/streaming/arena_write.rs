//! Handle inbound SharedMemRef (ArenaWrite) — reader side: the ref names a
//! slot of an arena imported from the peer.
//!
//! Validates the ref, hands the router the slot's content
//! (`streaming::SlotData`: in place, or as the copy proved against the
//! ref's digest when the arena checks integrity), and returns the slot to
//! its writer with a SlotRelease once the router has returned.
//!
//! Whether a ref carries a digest is the arena's own setting, so the arena
//! id, the payload's first byte, is read before the rest is decoded.
//!
//! Linux-only. The dispatch gates non-Linux with FrameDisallowedInState.

#[cfg(target_os = "linux")]
use std::sync::Arc;

#[cfg(target_os = "linux")]
use crate::v4::codec::streaming::{self, arena_write as codec};
#[cfg(target_os = "linux")]
use crate::v4::codec::CodecError;
#[cfg(target_os = "linux")]
use crate::v4::handlers::HandlerError;
#[cfg(target_os = "linux")]
use crate::v4::router::{ConnectionInfo, FrameRouter};
#[cfg(target_os = "linux")]
use crate::v4::streaming::{SlotRelease, shared_arena::SharedArena};
#[cfg(target_os = "linux")]
use crate::v4::wire::frame_kind::HandoffKind;
#[cfg(target_os = "linux")]
use crate::v4::wire::outbound::{OutboundFrame, Payload};

/// # Errors
///
/// A truncated or malformed ref; `ArenaUnknown` for an arena the peer has
/// not set up; `SharedMemRefInvalid` for a ref the arena does not hold in
/// flight at that generation, or whose digest its bytes do not match.
/// `proved` is the lane's buffer for the copy a digest is proved against,
/// kept from one slot to the next.
#[cfg(target_os = "linux")]
pub fn handle(
    imported: &[Arc<SharedArena>],
    proved: &mut Vec<u8>,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let arena_id = *payload
        .first()
        .ok_or(CodecError::Truncated { field: "arena_id", needed: 1, remaining: 0 })?;
    let arena = imported.get(usize::from(arena_id)).ok_or(HandlerError::ArenaUnknown { arena_id })?;

    let shmref = codec::decode(payload, arena.integrity_check())?;
    let data = arena
        .read(&shmref, proved)
        .ok_or(HandlerError::SharedMemRefInvalid { arena_id: shmref.arena_id, slot: shmref.slot })?;
    router.on_arena_write(info, &shmref, data);

    let release = SlotRelease::from(&shmref);
    outbound.push(OutboundFrame::Handoff {
        kind: HandoffKind::SlotRelease,
        payload: Payload::write(|buf| streaming::slot_release::encode(release, buf)),
    });
    Ok(())
}
