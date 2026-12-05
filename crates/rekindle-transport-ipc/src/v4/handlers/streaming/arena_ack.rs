//! Handle inbound ArenaAck — the peer's answer to our ArenaSetup.
//! OK: the peer imported the arena. REJECTED: it did not, and nothing more
//! is written to the arenas this end offered; their senders fall back to
//! the inline tier.
//!
//! Linux-only. The dispatch gates non-Linux with FrameDisallowedInState.

#[cfg(target_os = "linux")]
use crate::v4::codec::streaming::arena_ack as codec;
#[cfg(target_os = "linux")]
use crate::v4::handlers::HandlerError;
#[cfg(target_os = "linux")]
use crate::v4::streaming::send::OfferedArena;

#[cfg(target_os = "linux")]
pub fn handle(offered: &[OfferedArena], conn_id: u64, payload: &[u8]) -> Result<(), HandlerError> {
    match codec::decode(payload)? {
        codec::ArenaAckStatus::Ok => {
            tracing::info!(conn_id, "ArenaAck: peer imported the arena");
        }
        codec::ArenaAckStatus::Rejected => {
            tracing::warn!(conn_id, "ArenaAck: peer refused the arena, sending inline");
            offered.iter().for_each(OfferedArena::refuse);
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::v4::streaming::shared_arena::SharedArena;

    fn ack(status: codec::ArenaAckStatus) -> Vec<u8> {
        let mut buf = Vec::new();
        codec::encode(status, &mut buf);
        buf
    }

    #[test]
    fn a_refused_arena_carries_nothing_more_and_an_accepted_one_stays() {
        let config = crate::v4::config::SessionConfig::default();
        let arena = SharedArena::create(config.arena_slot_size, config.arena_slot_count, config.arena_integrity_check);
        let offered = [OfferedArena::new(arena.unwrap())];
        handle(&offered, 1, &ack(codec::ArenaAckStatus::Ok)).unwrap();
        assert!(!offered[0].is_refused());
        handle(&offered, 1, &ack(codec::ArenaAckStatus::Rejected)).unwrap();
        assert!(offered[0].is_refused());
    }
}
