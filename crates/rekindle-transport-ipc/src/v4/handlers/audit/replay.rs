//! AUDIT_REPLAY handler — give the peer's replayed packets to the inbound
//! chain.
//!
//! The replayed packets are the peer's, answering our AUDIT_GAP: they are
//! not retained here (retention holds our own outbound packets,
//! `audit::retention`). The read task verified each one and took its link
//! (`audit::replay::verified_links`); the frame's links go to audit_merge
//! (`ChainInput::Replayed`), which owns the inbound chain and places the
//! ones it is missing.
//!
//! Replay is a session-integrity operation. If the links cannot reach
//! audit_merge, the inbound chain's gap stays open for good, so a full
//! queue ends the session (`HandlerError::QueueFull`).

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::v4::audit::chain::LinkInput;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::audit_merge::ChainInput;

pub fn handle(chains: &mpsc::Sender<ChainInput>, replayed: Option<&Arc<[LinkInput]>>) -> Result<(), HandlerError> {
    let Some(links) = replayed.filter(|links| !links.is_empty()) else {
        return Ok(());
    };
    chains.try_send(ChainInput::Replayed(Arc::clone(links))).map_err(|_| HandlerError::QueueFull { queue: "audit_merge" })
}
