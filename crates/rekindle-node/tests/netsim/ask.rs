//! Asking a simulated node by the request's type, as the product's clients
//! do: the answer's type is the request's own
//! (`rekindle_ipc::protocol::Request::Answer`), so a scenario cannot read an
//! answer as another type and names no type of its own.
//!
//! `SimNode::ok`, `call` and `call_held` stay for what is deliberately raw:
//! a request expected to be refused or held, and the requests that are not
//! types yet.

use rekindle_ipc::protocol::Request;

use crate::harness::SimNode;

impl SimNode {
    /// Send `request`, which must succeed, and read its answer.
    ///
    /// # Panics
    /// The node refused it, or answered a shape that is not the request's
    /// answer: the Host and this type were built from different sources.
    pub async fn ask<R: Request>(&self, request: R) -> R::Answer {
        let data = self.ok(request.into()).await;
        serde_json::from_value(data).unwrap_or_else(|e| {
            panic!(
                "node {}: {} answered another shape: {e}",
                self.index,
                R::NAME
            )
        })
    }
}
