#![deny(unsafe_code)]
//! Encrypted IPC transport for the Rekindle platform.
//!
//! Sessions over Unix domain sockets, authenticated by a Noise IK
//! handshake and sealed frame by frame under keys that rotate within the
//! session; four lanes multiplexed on one connection; transfers under
//! receiver-granted credit; an audit chain both ends keep and compare.
//! The protocol is [`v4`], whose module documentation is the place to
//! start.

pub mod v4;
pub mod calibrate;

/// What tests and benches stand a connected pair up with. Not part of the
/// transport: built only with the `test-support` feature.
#[cfg(feature = "test-support")]
pub mod fixture;
