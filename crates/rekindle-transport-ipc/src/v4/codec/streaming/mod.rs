//! Wire format codecs for v4 streaming frame types.
//!
//! Encoders write into fixed or caller-provided buffers (no heap
//! allocation on the hot path). Decoders read exactly one frame through
//! `codec::decode_exact`.

pub mod arena_write;
pub mod slot_release;
pub mod arena_setup;
pub mod arena_ack;
pub mod dmabuf_ref;
