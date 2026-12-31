//! Opt-in executable provenance, shared by IPC diagnostics and status reporting.

pub use rekindle_types::display::build_identity::{describe, BuildIdentity};

/// This workspace source stamp with the supplied protocol compatibility identifier.
#[must_use]
pub fn current(protocol: &str) -> BuildIdentity {
    BuildIdentity {
        protocol: protocol.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        commit: env!("REKINDLE_BUILD_COMMIT").to_owned(),
        committed: env!("REKINDLE_BUILD_COMMITTED").to_owned(),
        state: env!("REKINDLE_BUILD_STATE").to_owned(),
        release: env!("REKINDLE_BUILD_RELEASE").to_owned(),
    }
}

/// Standalone version output requires neither a running service nor configuration.
pub const LONG_VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    "\nrelease: ",
    env!("REKINDLE_BUILD_RELEASE"),
    "\ncommit: ",
    env!("REKINDLE_BUILD_COMMIT"),
    "\ncommitted: ",
    env!("REKINDLE_BUILD_COMMITTED"),
    "\nsource: ",
    env!("REKINDLE_BUILD_STATE"),
    "\nprotocol: ",
    env!("REKINDLE_IPC_BUILD_ID"),
);
