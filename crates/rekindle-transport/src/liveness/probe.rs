//! A one-call probe of a peer's route (plan RH1r-c S2): the suspect round's
//! re-test of a route that went unanswered.

use crate::broadcast::node::TransportNode;

/// How a one-call probe of a peer's route ended ([`TransportNode::probe_route`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probed {
    /// It answered (a NAK too): it delivers.
    Answered,
    /// The blob did not import; the failure by kind.
    ImportFailed(&'static str),
    /// No answer came: it stays as it was; the failure by kind.
    Silent(&'static str),
}

impl TransportNode {
    /// Probe the peer route `blob` once with an `app_call` (plan RH1r-c
    /// S2). Veilid's import is idempotent (0.5.8 `route_remote.rs:21-28`),
    /// so a blob whose import it evicted is imported again and re-tested.
    /// Any answer, a NAK included, proves it delivers.
    pub async fn probe_route(&self, blob: &[u8]) -> Probed {
        let live = self.liveness();
        let target = match self.routes().import(blob) {
            Ok(target) => target,
            Err(e) => return Probed::ImportFailed(crate::error::TransportError::from(e).kind()),
        };
        match self.caller().call_direct(&target, live.peer_probe()).await {
            Ok(_) => Probed::Answered,
            Err(e) => Probed::Silent(e.kind()),
        }
    }
}
