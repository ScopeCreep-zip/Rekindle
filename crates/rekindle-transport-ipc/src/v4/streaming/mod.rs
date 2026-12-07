//! Streaming transport — shared-memory arena, DMA-BUF pass-through, tier selection.
//!
//! A persistent shared-memory arena whose slots are coordinated by atomic
//! compare-and-swap. The arena is created once per connection (when both
//! sides negotiate the SHARED_ARENA capability) and persists for the
//! connection's lifetime.
//!
//! # Bytes another process can write
//!
//! An arena's pages are mapped writable in both processes for as long as
//! the arena lives. Nothing the reader does stops the writer's process
//! from changing a slot's bytes while the reader looks at them: the slot
//! protocol asks it not to, and a faulty or hostile peer does not ask.
//! Such memory is therefore never handed out as a `&[u8]`, whose bytes the
//! language takes to be fixed for as long as the reference lives. It is
//! handed out as where it lies and how long it is ([`SlotBytes`]), to be
//! copied out or given to hardware by address, and a slot whose content
//! was proved against a digest is handed out as the private copy the
//! proof was made of ([`SlotData::Proved`]): proving the shared bytes and
//! then reading them again would prove nothing about the second read.

use std::marker::PhantomData;
use std::ptr::NonNull;

/// Transfer tier — available on all platforms for caller routing logic.
/// The decision function `select_tier()` is Linux-only because it
/// references `SharedArena` which requires memfd/mmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferTier {
    /// Payload ≤ 64 KiB or no arena: sealed and sent on the socket.
    Inline,
    /// Payload > 64 KiB, arena available. Zero-copy reader.
    SharedMem,
    /// Caller holds a DMA-BUF fd. GPU-to-GPU, zero CPU copy.
    DmaBuf,
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub mod memfd;

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub mod sidechannel;

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub mod shared_arena;

#[cfg(target_os = "linux")]
pub mod tier;

#[cfg(target_os = "linux")]
pub mod send;

pub mod dmabuf;

// ── What crosses the connection about a slot ────────────────────

/// Control message sent over the encrypted socket when a slot is
/// published. Variable-length on wire: 15 bytes (no integrity) or 47 bytes
/// (with BLAKE3 digest). See `codec::streaming::arena_write` for encoding.
///
/// # Wire overhead
///
/// A frame is a 32-byte envelope, a 2-byte prefix, the payload and a
/// 16-byte tag: 65 bytes for a ref without a digest, 97 with one, 57 for a
/// [`SlotRelease`]. At 120 frames a second one stream costs
/// (65 + 57) × 120 = 14,640 bytes a second beside 1.49 GiB a second of
/// frames in the arena. The ref is authenticated like every frame: a
/// forged one would name a slot its writer never published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedMemRef {
    pub arena_id: u8,
    pub slot: u16,
    pub generation: u32,
    pub offset: u32,
    pub length: u32,
    /// Present exactly when the arena was set up with integrity on.
    pub digest: Option<[u8; 32]>,
}

/// Control message sent over the encrypted socket when the reader is done
/// with a slot. 7 bytes on wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotRelease {
    pub arena_id: u8,
    pub slot: u16,
    pub generation: u32,
}

impl From<&SharedMemRef> for SlotRelease {
    /// The release of the slot `shmref` names: what its reader sends once
    /// it is done with the slot.
    fn from(shmref: &SharedMemRef) -> Self {
        Self { arena_id: shmref.arena_id, slot: shmref.slot, generation: shmref.generation }
    }
}

// ── A slot's bytes, as its reader is given them ─────────────────

/// How many bytes are copied out of shared memory at a time to be hashed.
const DIGEST_STRIDE: usize = 64 * 1024;

/// A run of bytes in memory another process can write: where it lies and
/// how long it is, for as long as the arena it lies in is borrowed. It is
/// read by copying out of it, or by handing its address to something that
/// reads memory as it is (a GPU upload, a write to a device): never
/// through a `&[u8]`.
#[derive(Clone, Copy)]
pub struct SlotBytes<'arena> {
    ptr: NonNull<u8>,
    len: usize,
    arena: PhantomData<&'arena [u8]>,
}

impl std::fmt::Debug for SlotBytes<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SlotBytes({} bytes)", self.len)
    }
}

#[allow(unsafe_code)]
impl SlotBytes<'_> {
    /// The `len` bytes at `ptr`.
    ///
    /// # Safety
    ///
    /// `ptr` must be valid for reads of `len` bytes for all of `'arena`:
    /// mapped, and not unmapped while the borrow lives. The bytes may
    /// change at any time.
    pub(crate) unsafe fn new(ptr: NonNull<u8>, len: usize) -> Self {
        Self { ptr, len, arena: PhantomData }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Where the bytes lie, for a consumer that reads memory by address.
    /// Valid for `len` bytes while the arena's borrow lives; what it reads
    /// there is whatever the writing process has left there by then.
    #[must_use]
    pub fn as_ptr(&self) -> *const u8 {
        self.ptr.as_ptr()
    }

    /// Replace `into`'s contents with a copy of the bytes, as they are
    /// while the copy is made.
    pub fn copy_to(&self, into: &mut Vec<u8>) {
        into.clear();
        into.reserve(self.len);
        // SAFETY: the source is valid for reads of `len` bytes (`new`);
        // the destination is `into`'s spare capacity, at least `len` bytes
        // after the reserve, which this process alone owns, so the two do
        // not overlap. No reference to the shared bytes is made. The
        // `len` bytes are initialised by the copy before the length says
        // so.
        unsafe {
            std::ptr::copy_nonoverlapping(self.ptr.as_ptr(), into.as_mut_ptr(), self.len);
            into.set_len(self.len);
        }
    }

    /// A copy of the bytes.
    #[must_use]
    pub fn to_vec(self) -> Vec<u8> {
        let mut copy = Vec::new();
        self.copy_to(&mut copy);
        copy
    }

    /// The BLAKE3 digest of the bytes as they are read: each stretch is
    /// copied out and the copy hashed. For a writer stating what it
    /// published; a reader proves a copy it keeps
    /// ([`SlotData::Proved`]), since these bytes may differ the next time
    /// they are read.
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        let mut stretch = vec![0u8; DIGEST_STRIDE.min(self.len)];
        let mut done = 0;
        while done < self.len {
            let take = stretch.len().min(self.len - done);
            // SAFETY: `done + take <= len`, so the source is within the
            // bytes valid for reads (`new`); the destination is this
            // function's own buffer of at least `take` bytes.
            unsafe { std::ptr::copy_nonoverlapping(self.ptr.as_ptr().add(done), stretch.as_mut_ptr(), take) };
            hasher.update(&stretch[..take]);
            done += take;
        }
        *hasher.finalize().as_bytes()
    }
}

/// A published slot's content, as its reader is given it.
#[derive(Debug, Clone, Copy)]
pub enum SlotData<'a> {
    /// The arena checks integrity: the content was copied out of the slot
    /// and the copy proved against the digest its writer stated. These
    /// are the proved bytes, which nothing can change.
    Proved(&'a [u8]),
    /// The arena does not check integrity: the content where it lies in
    /// the slot, which the writing process can still write.
    Shared(SlotBytes<'a>),
}

impl SlotData<'_> {
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Proved(bytes) => bytes.len(),
            Self::Shared(bytes) => bytes.len(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Where the content lies, for a consumer that reads memory by
    /// address; valid for `len` bytes while this is borrowed.
    #[must_use]
    pub fn as_ptr(&self) -> *const u8 {
        match self {
            Self::Proved(bytes) => bytes.as_ptr(),
            Self::Shared(bytes) => bytes.as_ptr(),
        }
    }

    /// Replace `into`'s contents with a copy of the content.
    pub fn copy_to(&self, into: &mut Vec<u8>) {
        match self {
            Self::Proved(bytes) => {
                into.clear();
                into.extend_from_slice(bytes);
            }
            Self::Shared(bytes) => bytes.copy_to(into),
        }
    }

    /// A copy of the content.
    #[must_use]
    pub fn to_vec(self) -> Vec<u8> {
        let mut copy = Vec::new();
        self.copy_to(&mut copy);
        copy
    }
}

/// 3840 × 2160 × 1.5 bytes/pixel (NV12, 12bpp)
pub const NV12_4K_FRAME_SIZE: usize = 3840 * 2160 * 3 / 2;
const _: () = assert!(NV12_4K_FRAME_SIZE == 12_441_600);

/// 3840 × 2160 × 3 bytes/pixel (P010, 24bpp)
pub const P010_4K_FRAME_SIZE: usize = 3840 * 2160 * 3;
const _: () = assert!(P010_4K_FRAME_SIZE == 24_883_200);

/// 3840 × 2160 × 4 bytes/pixel (BGRA, 32bpp)
pub const BGRA_4K_FRAME_SIZE: usize = 3840 * 2160 * 4;
const _: () = assert!(BGRA_4K_FRAME_SIZE == 33_177_600);

#[cfg(test)]
mod tests {
    use super::*;

    /// A view of `bytes`, which stand in for a slot.
    #[allow(unsafe_code)]
    fn view(bytes: &[u8]) -> SlotBytes<'_> {
        let ptr = NonNull::new(bytes.as_ptr().cast_mut()).expect("a slice's pointer is not null");
        // SAFETY: `bytes` is valid for reads of its length while borrowed.
        unsafe { SlotBytes::new(ptr, bytes.len()) }
    }

    #[test]
    fn a_slots_bytes_are_copied_out_whole_into_a_buffer_reused() {
        let content: Vec<u8> = (0..=255).collect();
        let mut into = vec![9; 1000];
        view(&content).copy_to(&mut into);
        assert_eq!(into, content, "what the buffer held before is gone");
        assert_eq!(view(&content).to_vec(), content);
        assert!(view(&[]).to_vec().is_empty() && view(&[]).is_empty());
    }

    #[test]
    fn the_digest_is_blake3_of_the_bytes_at_every_stride_boundary() {
        for len in [0, 1, DIGEST_STRIDE - 1, DIGEST_STRIDE, DIGEST_STRIDE + 1, 3 * DIGEST_STRIDE + 7] {
            let content: Vec<u8> = (0..len).map(|i| u8::try_from(i % 251).expect("below 251")).collect();
            assert_eq!(view(&content).digest(), *blake3::hash(&content).as_bytes(), "{len} bytes");
        }
    }

    #[test]
    fn proved_and_shared_content_read_alike() {
        let content = b"frame".to_vec();
        for data in [SlotData::Proved(&content), SlotData::Shared(view(&content))] {
            assert_eq!((data.len(), data.is_empty(), data.to_vec()), (5, false, content.clone()));
            assert_eq!(data.as_ptr(), content.as_ptr());
        }
    }
}
