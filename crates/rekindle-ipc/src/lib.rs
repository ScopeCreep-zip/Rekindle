//! IPC bus: encrypted local-socket communication between `rekindled` and
//! its frontends (Unix domain sockets; named pipes on Windows).
//!
//! This crate contains the complete IPC infrastructure for the `rekindled`
//! daemon and its clients. It has **zero knowledge** of Veilid, DHT, communities, or messaging
//! semantics. It is a generic encrypted IPC bus that routes typed messages
//! between agents.
//!
//! Adapted from `open-sesame/core-ipc` (~2,100 lines, 8 modules) and extended
//! for hyperscale agent orchestration (10K+ agents per node group).
//!
//! # Module Layout
//!
//! - `error` — Typed error taxonomy, no catch-all String variants [RC-1]
//! - `framing` — Postcard serialization + length-prefixed wire I/O [RC-2][RC-3]
//! - `transport` — UCred extraction, socket path resolution [RC-6][RC-18]
//! - `message` — `Message<T>` envelope, wire versioning, security levels [RC-16]
//! - `protocol` — `IpcRequest`/`IpcResponse`/`BusPayload` enums
//! - `api` — The same requests by name, with JSON fields, for scripts
//! - `noise_keys` — Key generation, persistence, tamper detection [RC-4][RC-16]
//! - `registry` — `ClearanceRegistry`: pubkey → identity mapping [RC-14]
//!
//! # Security Properties
//!
//! - `#![forbid(unsafe_code)]` on the whole crate (Windows pipe security goes
//!   through `interprocess`'s safe API)
//! - No `.unwrap()` on any data received from IPC [RC-2]
//! - Frame length validated before allocation [RC-3]
//! - UCred same-UID enforcement on every connection [RC-6]
//! - Noise IK mutual authentication with UCred prologue binding [RC-4]
//! - Private keys zeroized on drop via `ZeroizingKeypair` [RC-16]
//! - Atomic key file writes (tmp + fsync + rename) [RC-4]
//! - Agent names validated against `[a-zA-Z0-9_-]+` [RC-5]

// [RC-2] Deny unwrap in this module tree for IPC safety.
// Note: this is enforced by workspace clippy config (clippy::unwrap_used = deny).

#![forbid(unsafe_code)]
// Byte-index string slicing panics inside a multi-byte character; cut with
// `rekindle_utils::text::{prefix, abbreviate}` instead (plan C2).
#![deny(clippy::string_slice)]

#[cfg(all(feature = "webdriver-test", not(debug_assertions)))]
compile_error!("the webdriver-test feature is for debug builds only");

pub mod api;
pub mod build_identity;
pub mod client;
pub mod error;
pub mod event_router;
pub mod framing;
pub mod host_api;
pub mod media_channel;
pub mod message;
pub mod noise;
pub mod noise_keys;
mod noise_resolver;
pub mod protocol;
pub mod registry;
pub mod server;
pub mod transport;

#[cfg(test)]
mod connect_retry_tests;
#[cfg(test)]
mod intent_wire_tests;
#[cfg(test)]
mod media_transport_tests;
#[cfg(test)]
mod routing_tests;
#[cfg(test)]
mod stream_tests;

// Re-exports for convenience.
pub use client::BusClient;
pub use error::{IpcError, Result};
pub use framing::{decode_frame, encode_frame, MAX_APP_FRAME, MAX_NOISE_MESSAGE};
pub use host_api::{Caller, ConnId, HostApi};
pub use media_channel::{media_channel, MediaReceiver, MediaSender};
pub use message::{
    AgentType, Message, MessageContext, NodeClock, NodeTime, SecurityLevel, Timestamp, WIRE_VERSION,
};
pub use noise::NoiseTransport;
pub use noise_keys::{generate_keypair, ZeroizingKeypair, NOISE_PARAMS};
pub use protocol::{BusPayload, CommunityRequest, IpcRequest, IpcResponse, SubscriptionFilter};
pub use registry::ClearanceRegistry;
pub use server::BusServer;
pub use transport::{runtime_dir, socket_path, PeerCredentials};

#[cfg(test)]
mod wire_tests;
