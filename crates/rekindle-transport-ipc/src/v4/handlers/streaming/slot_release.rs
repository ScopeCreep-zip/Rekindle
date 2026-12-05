//! Handle inbound SlotRelease — writer side: the peer has read a slot of
//! an arena this end writes.
//! Reclaims slot via CAS: IN_FLIGHT(N) → FREE(N+1).
//!
//! Linux-only. The dispatch gates non-Linux with FrameDisallowedInState.

#[cfg(target_os = "linux")]
use crate::v4::codec::streaming::slot_release as codec;
#[cfg(target_os = "linux")]
use crate::v4::handlers::HandlerError;
#[cfg(target_os = "linux")]
use crate::v4::streaming::send::OfferedArena;

#[cfg(target_os = "linux")]
pub fn handle(offered: &[OfferedArena], payload: &[u8]) -> Result<(), HandlerError> {
    let release = codec::decode(payload)?;

    let arena = offered
        .get(usize::from(release.arena_id))
        .ok_or(HandlerError::ArenaUnknown { arena_id: release.arena_id })?;

    if !arena.return_slot(&release) {
        tracing::warn!(
            arena_id = release.arena_id,
            slot = release.slot,
            generation = release.generation,
            "SlotRelease: CAS failed"
        );
    }

    Ok(())
}
