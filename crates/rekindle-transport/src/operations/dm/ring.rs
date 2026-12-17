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
}

/// Select a General route with one bounded re-read and no route probe.
pub async fn general_route(host: &dyn FriendHost, peer: &str) -> Option<RingRoute> {
    let node = host.node().ok()?;
    let cached = import(&node, peer);
    let (blob, target) = if let Some(cached) = cached {
        tracing::debug!(operation = "ring route", route = "cached");
        cached
    } else {
        route_health::reread_for_ring(host, &node, peer).await;
        let reread = import(&node, peer);
        tracing::debug!(
            operation = "ring route",
            route = if reread.is_some() { "reread" } else { "none" }
        );
        reread?
    };
    Some(RingRoute {
        node,
        peer: peer.to_owned(),
        target,
        blob,
    })
}

fn import(node: &TransportNode, peer: &str) -> Option<(Vec<u8>, PeerTarget)> {
    let blob = route::cached(node, peer)?;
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
        use crate::error::TransportError;
        match self
            .node
            .caller()
            .call_direct_recorded(&self.target, datagram)
            .await
        {
            Ok(reply) => match answer_of(reply) {
                CallAnswer::Receipt => "received",
                CallAnswer::Refused => "refused",
                CallAnswer::RetryLater => "deferred",
                CallAnswer::Reply(_) => "unexpected reply",
            },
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
