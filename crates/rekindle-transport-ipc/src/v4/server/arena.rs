//! The listener's shared-memory streaming bootstrap: the SEQPACKET
//! sidechannel both ends pass fds on, and the arena the listener writes.
//! The arena's ArenaSetup frame follows once the connection can send
//! (`streaming::send::OfferedArena::setup`).
//!
//! Shared-memory streaming is Linux's (memfd, SCM_RIGHTS over SEQPACKET).
//! Both ends of a connection run on one kernel, so on any other target
//! neither end offers or expects a sidechannel.

use crate::v4::config::SessionConfig;
use crate::v4::io::connection::ArenaBootstrap;
use crate::v4::wire::capability::CapabilityBits;

/// The connection cannot carry the session: the dialler was not told
/// whether it gets a sidechannel, so it does not know where the first
/// frame starts.
#[derive(Debug)]
pub struct OfferFailed(pub std::io::Error);

impl std::fmt::Display for OfferFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the sidechannel offer was not sent: {}", self.0)
    }
}

impl std::error::Error for OfferFailed {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// For a session that negotiated `SHARED_ARENA`: create the sidechannel
/// and the listener's arena, queue the arena's fds on the sidechannel, and
/// then pass the dialler its end, so the fds are there when the end
/// arrives. When the sidechannel or the arena cannot be made, the dialler
/// is told there is none and the connection streams inline.
///
/// # Errors
///
/// `OfferFailed` when the dialler could not be told either way.
pub async fn bootstrap(
    stream: &tokio::net::UnixStream,
    config: &SessionConfig,
    active_capabilities: CapabilityBits,
    conn_id: u64,
) -> Result<ArenaBootstrap, OfferFailed> {
    #[cfg(target_os = "linux")]
    {
        use crate::v4::streaming::sidechannel::{self, SideChannelError};

        if !active_capabilities.contains(CapabilityBits::SHARED_ARENA) {
            return Ok(ArenaBootstrap::default());
        }
        let prepared = prepare(config, conn_id);
        let dialler_end = prepared.as_ref().map(|(_, dialler_end)| dialler_end);
        sidechannel::offer_over_stream(stream, dialler_end).await.map_err(|error| {
            OfferFailed(match error {
                SideChannelError::SendFailed(source) => source,
                other => std::io::Error::other(other),
            })
        })?;
        Ok(prepared.map(|(bootstrap, _)| bootstrap).unwrap_or_default())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let (_, _, _, _) = (stream, config, active_capabilities, conn_id);
        Ok(ArenaBootstrap::default())
    }
}

/// The listener's bootstrap and the dialler's end of its sidechannel, with
/// the listener's arena fds already queued for the dialler; `None`, logged,
/// when any of it cannot be made.
#[cfg(target_os = "linux")]
fn prepare(config: &SessionConfig, conn_id: u64) -> Option<(ArenaBootstrap, crate::v4::streaming::sidechannel::SideChannel)> {
    use std::sync::Arc;

    use crate::v4::streaming::send::OfferedArena;
    use crate::v4::streaming::shared_arena::SharedArena;
    use crate::v4::streaming::sidechannel::SideChannel;

    let (listener_end, dialler_end) = SideChannel::create_pair()
        .inspect_err(|error| tracing::warn!(conn_id, %error, "sidechannel: not created, streaming inline"))
        .ok()?;
    let arena = SharedArena::create(config.arena_slot_size, config.arena_slot_count, config.arena_integrity_check)
        .inspect_err(|error| tracing::warn!(conn_id, %error, "arena: not created, streaming inline"))
        .ok()?;
    listener_end
        .send_arena_fds(arena.arena_fd(), arena.states_fd())
        .inspect_err(|error| tracing::warn!(conn_id, %error, "arena: fds not queued, streaming inline"))
        .ok()?;
    let bootstrap = ArenaBootstrap {
        offered: vec![OfferedArena::new(arena)],
        pending_fds: None,
        sidechannel: Some(Arc::new(listener_end)),
    };
    Some((bootstrap, dialler_end))
}
