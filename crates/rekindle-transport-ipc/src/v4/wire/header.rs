//! StreamHeaderWire — the 32-byte inner header for Data Lane frames.
//!
//! Layout:
//!   offset 0:  frame_class   (u8, always 0x02)
//!   offset 1:  frame_kind    (u8)
//!   offset 2:  stream_id     (u8)
//!   offset 3:  reserved      (u8, zero)
//!   offset 4:  chunk_index   (u32 LE)
//!   offset 8:  nonce         (u64 LE)
//!   offset 16: header_mac    ([u8; 16])

use static_assertions::const_assert_eq;

/// On-wire Stream Header structure.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct StreamHeaderWire {
    pub frame_class: u8,
    pub frame_kind: u8,
    pub stream_id: u8,
    pub reserved: u8,
    pub chunk_index: u32,
    pub nonce: u64,
    pub header_mac: [u8; 16],
}

const_assert_eq!(std::mem::size_of::<StreamHeaderWire>(), 32);

/// Byte offsets within StreamHeaderWire.
pub mod offsets {
    pub const FRAME_CLASS: usize = 0;
    pub const FRAME_KIND: usize = 1;
    pub const STREAM_ID: usize = 2;
    pub const RESERVED: usize = 3;
    pub const CHUNK_INDEX: usize = 4;
    pub const NONCE: usize = 8;
    pub const HEADER_MAC: usize = 16;

    /// Bytes covered by the HeaderMAC (everything before the MAC field).
    pub const MAC_INPUT_LEN: usize = 16;
}
