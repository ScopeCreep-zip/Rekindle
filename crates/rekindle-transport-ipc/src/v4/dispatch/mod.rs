//! Layer 3: Dispatch — single match routing (class, kind) → handler.

pub mod inbound;
/// Lane state as a test builds it. Not part of the transport: built only
/// with the `test-support` feature.
#[cfg(feature = "test-support")]
pub mod test_helpers;
