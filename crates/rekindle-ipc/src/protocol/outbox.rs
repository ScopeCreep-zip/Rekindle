//! The outbox (plan E2.5), carried as `IpcRequest::Outbox`: what the user
//! does with a send that failed. A row is a direct message, a handshake row
//! (a friend request, an invite's redemption) or a channel post, named by
//! its client id, so these are no conversation's own requests.

use super::request::{domain, request};
use super::AgentCapability::ImWrite;

request! {
    /// Retry the row `client_id`: queued again under the same id, so the
    /// peer keeps one copy and no new row is stored.
    #[derive(Debug)]
    Retry { client_id: String },
    "OutboxRetry", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// Discard the failed row `client_id`: it settles failed and leaves its
    /// stream, so the rows behind it go on.
    #[derive(Debug)]
    Discard { client_id: String },
    "OutboxDiscard", Write, Authenticated, Some(ImWrite) => ()
}

domain! {
    /// An outbox request. The order is the wire: a request is added at the
    /// end.
    OutboxRequest in Outbox {
        Retry,
        Discard,
    }
}
