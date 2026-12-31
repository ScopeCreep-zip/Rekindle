//! `IpcRequest`'s `Debug`. A domain's requests state their own, secrets
//! redacted there; the requests of the gate and the bus are formatted here:
//! body content as a length only, never message text.

use super::domains::of_domain;
use super::IpcRequest;

impl std::fmt::Debug for IpcRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        of_domain!(self, request => std::fmt::Debug::fmt(request, f), {
            // `IntentProof`'s own `Debug` redacts a passphrase.
            Self::IntentCommit { intent_id, proof } => f
                .debug_struct("IntentCommit")
                .field("intent_id", intent_id)
                .field("proof", proof)
                .finish(),
            Self::IntentCancel { intent_id } => f
                .debug_struct("IntentCancel")
                .field("intent_id", intent_id)
                .finish(),
            Self::Undo { id } => f.debug_struct("Undo").field("id", id).finish(),
            Self::Subscribe { filters, from } => f
                .debug_struct("Subscribe")
                .field("filter_count", &filters.len())
                .field("from", from)
                .finish(),
            Self::Unsubscribe { filters } => f
                .debug_struct("Unsubscribe")
                .field("filter_count", &filters.len())
                .finish(),
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverPostSkippingLocalPermission {
                channel,
                body,
                reply_to,
            } => f
                .debug_struct(self.name())
                .field("channel", channel)
                .field("body_len", &body.len())
                .field("reply_to", reply_to)
                .finish(),
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverHoldGovernanceOps { community }
            | Self::WebdriverReleaseGovernanceOps { community } => f
                .debug_struct(self.name())
                .field("community", community)
                .finish(),
        })
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
mod tests;
