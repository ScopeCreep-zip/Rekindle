//! Buffer primitives for parallel, ordered, and credit-bounded pipelines.
//!
//! This crate provides four primitives and three trait seams that eliminate
//! choke-point-class mistakes by construction:
//!
//! - [`ReorderWindow`] — delivery in sequence, memory only for what waits
//! - [`SlabPool`] — closed-loop reusable-slab pool with return-gated reclaim
//! - [`CreditGuard`] — open-loop atomic CAS credit counter with ceiling
//! - [`DispatchQueue`] — bounded MPMC fan-out to workers
//!
//! The crate is transport-, runtime-, and crypto-agnostic. It compiles and
//! passes its test suite with zero dependency on tokio, io-uring, snow,
//! aws-lc-rs, blake3, or any rekindle wire type.
//!
//! # Litmus test
//!
//! `cargo tree --no-default-features` must show none of the forbidden crates.
//! This is CI-enforced acceptance criterion #1.

#![forbid(unsafe_op_in_unsafe_fn)]
#![deny(missing_docs, unused_imports, dead_code)]
#![warn(clippy::pedantic)]
#![allow(
    clippy::module_name_repetitions,
    clippy::must_use_candidate,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::similar_names,
    clippy::cast_possible_truncation
)]

mod loom_shim;

pub mod pool;
pub mod credit;
pub mod dispatch;
pub mod traits;
pub mod window;

#[cfg(feature = "seen-set")]
pub mod seen;

#[cfg(feature = "tokio")]
pub mod adapters {
    //! Runtime-specific [`WakeSink`](crate::traits::WakeSink) adapters.
    pub mod tokio;
}

// Re-exports: the public API surface.
pub use crate::pool::{SlabPool, SlabGuard};
pub use crate::credit::CreditGuard;
pub use crate::dispatch::DispatchQueue;
pub use crate::traits::{ReturnGate, SlotLifecycle, WakeSink};
pub use crate::traits::{ImmediateReturn, NoOpLifecycle, SpinWake};
pub use crate::window::{make_room, release_unused, Refused, ReorderWindow};

#[cfg(feature = "seen-set")]
pub use crate::seen::OpaqueSeenSet;
