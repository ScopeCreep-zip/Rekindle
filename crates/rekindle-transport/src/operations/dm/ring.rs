//! One routed attempt of an authenticated group ring transaction.

use std::sync::Arc;

use rekindle_codec::capnp_codec::direct::DirectBody;
use rekindle_records::port::{DispatchCheck, PeerTarget};

use super::send::{answer_of, CallAnswer};
use super::{frame, route, route_health};
use crate::broadcast::node::TransportNode;
use crate::operations::friend::FriendHost;

/// The route selected for this attempt.
pub struct RingRoute {
    node: Arc<TransportNode>,
    peer: String,
    target: PeerTarget,
    blob: Vec<u8>,
    /// The route generation when the ring re-read named the evicted blob
    /// it is sent on: the ring is that blob's probe, and an answer to it
    /// re-admits the blob ([`route::readmit_if_unchanged`]).
    probe: Option<u64>,
}

/// Select a General route with one bounded re-read and no route probe.
pub async fn general_route(host: &dyn FriendHost, peer: &str) -> Option<RingRoute> {
    let node = host.node().ok()?;
    let cached = import(&node, peer);
    let (blob, target, probe) = if let Some((blob, target)) = cached {
        tracing::debug!(operation = "ring route", route = "cached");
        (blob, target, None)
    } else {
        let evicted = route_health::reread_for_ring(host, &node, peer).await;
        let (reread, probe) = match evicted {
            Some((blob, generation)) => (import_blob(&node, peer, blob), Some(generation)),
            None => (import(&node, peer), None),
        };
        tracing::debug!(
            operation = "ring route",
            route = match (&reread, probe) {
                (Some(_), Some(_)) => "evicted, probed by the ring",
                (Some(_), None) => "reread",
                (None, _) => "none",
            }
        );
        let (blob, target) = reread?;
        (blob, target, probe)
    };
    Some(RingRoute {
        node,
        peer: peer.to_owned(),
        target,
        blob,
        probe,
    })
}

fn import(node: &TransportNode, peer: &str) -> Option<(Vec<u8>, PeerTarget)> {
    import_blob(node, peer, route::answered(node, peer)?)
}

fn import_blob(node: &TransportNode, peer: &str, blob: Vec<u8>) -> Option<(Vec<u8>, PeerTarget)> {
    if let Ok(target) = node.import_route(&blob) {
        Some((blob, target))
    } else {
        route::invalidate_blob(node, peer, &blob);
        None
    }
}

/// Newly seal a body using the accepted pair's established ratchet.
pub async fn seal(host: &dyn FriendHost, peer: &str, body: &DirectBody) -> Option<Vec<u8>> {
    let frame = frame::departure_frame(host, peer, body).await.ok()??;
    frame::wire(&frame).ok()
}

impl RingRoute {
    /// Send an offer or cancel. Classify the transport reply without
    /// opening it or changing the application state.
    pub async fn call(self, host: &dyn FriendHost, datagram: Vec<u8>) -> &'static str {
        let result = self
            .node
            .caller()
            .call_direct_recorded(&self.target, datagram)
            .await
            .map(Some);
        self.classify(host, result).await
    }

    /// Send an acknowledgement only while `check` permits it, read before
    /// every routed attempt; "withheld" when it no longer does. Classified
    /// as [`Self::call`].
    pub async fn call_if(
        self,
        host: &dyn FriendHost,
        datagram: Vec<u8>,
        check: &DispatchCheck<'_>,
    ) -> &'static str {
        let result = self
            .node
            .caller()
            .call_direct_if(&self.target, datagram, check)
            .await;
        self.classify(host, result).await
    }

    async fn classify(
        &self,
        host: &dyn FriendHost,
        result: crate::error::Result<Option<Vec<u8>>>,
    ) -> &'static str {
        use crate::error::TransportError;
        match result {
            Ok(None) => "withheld",
            Ok(Some(reply)) => {
                // Any answer, a refusal included, shows the route delivers:
                // the evicted blob this ring probed is re-admitted.
                if let Some(generation) = self.probe {
                    route::readmit_if_unchanged(
                        &self.node,
                        &self.peer,
                        self.blob.clone(),
                        generation,
                    );
                }
                match answer_of(reply) {
                    CallAnswer::Receipt => "received",
                    CallAnswer::Refused => "refused",
                    CallAnswer::RetryLater => "deferred",
                    CallAnswer::Reply(_) => "unexpected reply",
                }
            }
            Err(TransportError::Timeout { .. }) => {
                route_health::reread_for_ring(host, &self.node, &self.peer).await;
                "unanswered"
            }
            Err(TransportError::RouteUnusable { .. }) => {
                route::invalidate_blob(&self.node, &self.peer, &self.blob);
                "unanswered"
            }
            Err(_) => "failed",
        }
    }

    /// Send one explicit control as a statement.
    pub async fn statement(self, datagram: Vec<u8>) -> bool {
        self.statement_if(datagram, None).await.unwrap_or(false)
    }

    /// Check permission before every routed attempt of a sealed statement.
    ///
    /// # Errors
    /// The permission check or the send failed.
    pub async fn statement_if(
        self,
        datagram: Vec<u8>,
        check: Option<&DispatchCheck<'_>>,
    ) -> crate::error::Result<bool> {
        // A statement is unanswered: it proves nothing, so it never goes
        // on an evicted blob before an answer re-admits it.
        if self.probe.is_some() {
            tracing::debug!(
                operation = "ring route",
                outcome = "evicted route awaits an answer"
            );
            return Ok(false);
        }
        let result = self
            .node
            .sender()
            .send_direct_recorded(&self.target, datagram, check)
            .await;
        if matches!(
            result,
            Err(crate::error::TransportError::RouteUnusable { .. })
        ) {
            route::invalidate_blob(&self.node, &self.peer, &self.blob);
        }
        result
    }
}
