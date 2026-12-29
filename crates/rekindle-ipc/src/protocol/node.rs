//! What the node serves of itself, carried as `IpcRequest::Node`: its
//! status, stopping it, and the factory reset, which empties it of every
//! identity and stops it.
//!
//! Each request is a type here, with its answer, its name, its lane and who
//! may send it stated once, beside it ([`Request`](super::Request)). No
//! agent stops or empties the node.

use rekindle_types::display::StatusSnapshot;

use super::request::{domain, request};

request! {
    /// The node's status, in any state: the compact status, subscription
    /// health and the diagnostic checks. A renderer decides how much to show.
    #[derive(Debug)]
    Status,
    "Status", Query, Open, None => StatusSnapshot
}

request! {
    /// Stop the node: drain connections, stop the transport, exit. Answered
    /// before the process exits; asked again while stopping, it succeeds.
    #[derive(Debug)]
    Shutdown,
    "Shutdown", Exclusive, Authenticated, None => ()
}

request! {
    /// Factory reset: delete every identity and the node's storage, then
    /// stop; the node starts again empty. Protected.
    #[derive(Debug)]
    Wipe,
    "NodeWipe", Exclusive, Open, None => ()
}

domain! {
    /// A request the node serves of itself. The order is the wire: a
    /// request is added at the end.
    NodeRequest in Node {
        Status,
        Shutdown,
        Wipe,
    }
}
