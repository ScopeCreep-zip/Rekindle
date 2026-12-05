//! Handle inbound ArenaSetup: the peer announces an arena it writes.
//! Imports it from the fds that crossed the sidechannel and answers
//! ArenaAck. Its id is its place among the arenas imported from the peer.
//!
//! Linux-only. The dispatch gates non-Linux with FrameDisallowedInState.

#[cfg(target_os = "linux")]
use std::sync::Arc;

#[cfg(target_os = "linux")]
use crate::v4::codec::streaming::{arena_ack::{self, ArenaAckStatus}, arena_setup as codec};
#[cfg(target_os = "linux")]
use crate::v4::handlers::HandlerError;
#[cfg(target_os = "linux")]
use crate::v4::streaming::shared_arena::SharedArena;
#[cfg(target_os = "linux")]
use crate::v4::wire::frame_kind::HandoffKind;
#[cfg(target_os = "linux")]
use crate::v4::wire::outbound::{OutboundFrame, Payload};

#[cfg(target_os = "linux")]
pub fn handle(
    imported: &mut Vec<Arc<SharedArena>>,
    pending_arena_fds: &mut Option<(std::os::unix::io::OwnedFd, std::os::unix::io::OwnedFd)>,
    sidechannel: Option<&crate::v4::streaming::sidechannel::SideChannel>,
    outbound: &mut Vec<OutboundFrame>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let setup = codec::decode(payload)?;

    // The arena's fds: received before the session's lanes started, or
    // queued on the sidechannel before this frame was sent.
    let fds = pending_arena_fds.take().or_else(|| {
        sidechannel?.recv_arena_fds().inspect_err(|error| tracing::warn!(%error, "ArenaSetup: arena fds not received")).ok()
    });
    let status = import(imported, fds, &setup);
    outbound.push(OutboundFrame::Handoff {
        kind: HandoffKind::ArenaAck,
        payload: Payload::write(|buf| arena_ack::encode(status, buf)),
    });
    Ok(())
}

/// Import the arena `setup` describes from `fds` under the next arena id,
/// answering whether it was mapped.
#[cfg(target_os = "linux")]
fn import(
    imported: &mut Vec<Arc<SharedArena>>,
    fds: Option<(std::os::unix::io::OwnedFd, std::os::unix::io::OwnedFd)>,
    setup: &codec::ArenaSetupPayload,
) -> ArenaAckStatus {
    let Some((arena_fd, states_fd)) = fds else {
        tracing::warn!("ArenaSetup without pending fds");
        return ArenaAckStatus::Rejected;
    };
    // Arena ids are one byte on the wire: an arena past them is refused,
    // never given an id another arena holds.
    let Ok(arena_id) = u8::try_from(imported.len()) else {
        tracing::warn!(arenas = imported.len(), "ArenaSetup beyond the arena id space");
        return ArenaAckStatus::Rejected;
    };
    match SharedArena::receive_and_import(
        arena_fd,
        states_fd,
        setup.slot_size as usize,
        usize::from(setup.slot_count),
        setup.integrity != 0,
    ) {
        Ok(arena) => {
            // Mapped here, its pages brought in off this lane.
            let arena = Arc::new(arena);
            arena.make_resident_off_executor();
            imported.push(arena);
            tracing::info!(arena_id, slot_size = setup.slot_size, slot_count = setup.slot_count, "arena imported");
            ArenaAckStatus::Ok
        }
        Err(error) => {
            tracing::warn!(?error, "arena import failed");
            ArenaAckStatus::Rejected
        }
    }
}
