//! The send gate shared by gossip and its callers.

use std::sync::Arc;

/// Whether a send is still wanted, read immediately before each hand-off
/// to Veilid (a peer's first send, its retry over a re-resolved route, a
/// held broadcast's drain). The caller owns its meaning; gossip only asks
/// it. A voice channel's join-like announcements stop being wanted once
/// our leave of that channel began, so a fan-out still re-resolving a
/// stale route never hands a join off after the leave. A send whose check
/// passed and is inside Veilid when it flips can still arrive.
pub type StillWanted = Arc<dyn Fn() -> bool + Send + Sync>;
