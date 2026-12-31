//! Request classification: each `IpcRequest`'s stable name (for the audit
//! log), the dispatch lane it runs in, and the clearance it requires.

use super::domains::of_domain;
use super::IpcRequest;
use crate::message::SecurityLevel;

/// How a request may overlap the requests in flight with it.
///
/// The daemon dispatches every request as its own task. `Write` requests
/// share a lane with each other; an `Exclusive` request — one that loads,
/// replaces or removes the identity or its signing key — waits for every
/// in-flight write and holds the lane alone, so no write that cloned the
/// signing key can complete after a lock. `Query` requests take no lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Query,
    Write,
    Exclusive,
}

impl IpcRequest {
    /// The variant name, without its fields.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.class().0
    }

    /// The dispatch lane this request runs in.
    #[must_use]
    pub fn lane(&self) -> Lane {
        self.class().1
    }

    /// The clearance the sending connection needs (plan D1), checked by the
    /// daemon against the level the bus server stamped. `Open`: the
    /// locked-state requests, each proved by a passphrase or a typed phrase
    /// (and `Status`). `Admin`: agents, policy, and moving the identity's
    /// key (rotate, export). `Authenticated`: everything else.
    #[must_use]
    pub fn required_clearance(&self) -> SecurityLevel {
        self.class().2
    }

    fn class(&self) -> (&'static str, Lane, SecurityLevel) {
        use Lane::{Query, Write};
        use SecurityLevel::{Authenticated, Open};
        of_domain!(self, request => request.class(), {
            // The gate checks who may commit (plan D3.3); the held request
            // runs in its own lane.
            Self::IntentCommit { .. } => ("IntentCommit", Write, Open),
            Self::IntentCancel { .. } => ("IntentCancel", Write, Open),
            Self::Undo { .. } => ("Undo", Write, Authenticated),
            Self::Subscribe { .. } => ("Subscribe", Query, Authenticated),
            Self::Unsubscribe { .. } => ("Unsubscribe", Query, Authenticated),
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverPostSkippingLocalPermission { .. } => {
                ("WebdriverPostSkippingLocalPermission", Write, Authenticated)
            }
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverHoldGovernanceOps { .. } => {
                ("WebdriverHoldGovernanceOps", Write, Authenticated)
            }
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverReleaseGovernanceOps { .. } => {
                ("WebdriverReleaseGovernanceOps", Write, Authenticated)
            }
        })
    }
}

#[cfg(test)]
#[path = "lane_tests.rs"]
mod tests;
