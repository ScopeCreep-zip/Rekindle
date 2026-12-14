//! One routed attempt of an authenticated group ring transaction.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use rekindle_codec::capnp_codec::direct::DirectBody;
use rekindle_records::port::PeerTarget;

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
        cached
    } else {
        route_health::reread_for_ring(host, &node, peer).await;
        import(&node, peer)?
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

    /// Dispatch a sealed acknowledgement only while its binding permits it.
    pub async fn acknowledge(self, datagram: Vec<u8>, permit: &AtomicBool) -> bool {
        let sender = self.node.sender();
        permit.load(Ordering::SeqCst)
            && self.statement_result(&sender.send_direct_recorded(&self.target, datagram).await)
    }

    /// Send one explicit control as a statement.
    pub async fn statement(self, datagram: Vec<u8>) -> bool {
        let result = self
            .node
            .sender()
            .send_direct_recorded(&self.target, datagram)
            .await;
        self.statement_result(&result)
    }

    fn statement_result(&self, result: &crate::error::Result<()>) -> bool {
        match result {
            Ok(()) => true,
            Err(crate::error::TransportError::RouteUnusable { .. }) => {
                route::invalidate_blob(&self.node, &self.peer, &self.blob);
                false
            }
            Err(_) => false,
        }
    }
}
