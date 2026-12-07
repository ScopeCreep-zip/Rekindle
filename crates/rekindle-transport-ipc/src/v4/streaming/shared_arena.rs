//! SharedArena — persistent shared-memory arena with atomic CAS slot coordination.
//!
//! # Architecture
//!
//! The arena is two separate memfds:
//! - **Arena memfd**: `slot_count × slot_size` bytes of payload data. Both
//!   processes mmap this MAP_SHARED and read/write slot regions directly.
//! - **States memfd**: `slot_count × 64` bytes of cache-line-padded AtomicU64
//!   slot states. Separate from the arena to prevent false sharing between
//!   state cachelines and payload data.
//!
//! # Three-State Writer-Owned Model
//!
//! ```text
//!   FREE(N) ─→ ACQUIRED(N) ─→ IN_FLIGHT(N) ─→ FREE(N+1)
//!                   │
//!                   └── Drop(SlotGuard) ─→ FREE(N) [rollback, gen unchanged]
//! ```
//!
//! All state transitions are `compare_exchange` operations. The reader validates
//! via atomic load, reads the payload (zero-copy pointer), and sends SlotRelease
//! over the encrypted socket. The writer CAS's `IN_FLIGHT(N) → FREE(N+1)` on
//! receipt of SlotRelease.
//!
//! # Cross-Process Shared Memory
//!
//! Both processes have writable mappings of the same physical pages for
//! the arena's whole life. The slot protocol says who writes a slot when;
//! nothing enforces it, and a faulty or hostile peer can write any byte at
//! any time. No reference, shared or exclusive, is therefore ever made to
//! slot memory: it is written and read through raw pointer copies, and a
//! reader is given a slot's bytes as [`SlotData`] (`streaming`, "Bytes
//! another process can write"). A slot proved against its digest is proved
//! as a private copy, which is what the reader is then given.
//!
//! # Safety Invariants
//!
//! - `arena_base` is a non-null pointer to a MAP_SHARED mmap region valid for
//!   the arena's lifetime. `munmap` is called in `Drop`.
//! - `states_base` is a non-null pointer to a MAP_SHARED mmap region of
//!   `PaddedSlotState` entries. All access goes through `AtomicU64` operations.
//! - Slot regions are disjoint within the protocol. Only one `SlotGuard` can
//!   exist per slot at a time, enforced by the CAS transition `FREE → ACQUIRED`.
//! - Cross-process atomics on MAP_SHARED pages are correct because the kernel
//!   maps the same physical pages into both address spaces. `AtomicU64`
//!   operations use compiler atomic intrinsics that emit the correct barriers
//!   per architecture (LOCK CMPXCHG on x86-64, LDAXR/STLXR on ARM64).

use std::io;
use std::os::unix::io::{AsFd, BorrowedFd, OwnedFd};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::memfd;
use super::{SharedMemRef, SlotBytes, SlotData, SlotRelease};

// ── Slot states ─────────────────────────────────────────────────

const FREE: u32 = 0;
const ACQUIRED: u32 = 1;
const IN_FLIGHT: u32 = 2;

/// Pack generation and state into a single u64.
/// Layout: `[generation:32][state:32]`
#[inline]
const fn pack(generation: u32, state: u32) -> u64 {
    ((generation as u64) << 32) | (state as u64)
}

#[inline]
const fn unpack_state(packed: u64) -> u32 {
    (packed & 0xFFFF_FFFF) as u32
}

#[inline]
const fn unpack_generation(packed: u64) -> u32 {
    (packed >> 32) as u32
}

// ── Cache-line padded state ─────────────────────────────────────

/// Each slot state occupies one full cache line (64 bytes) to prevent
/// false sharing between adjacent slots under concurrent CAS operations.
#[repr(C, align(64))]
pub(crate) struct PaddedSlotState {
    pub(crate) state: AtomicU64,
    _pad: [u8; 56],
}

const _: () = assert!(core::mem::size_of::<PaddedSlotState>() == 64);
const _: () = assert!(core::mem::align_of::<PaddedSlotState>() == 64);

// ── Error type ──────────────────────────────────────────────────

#[derive(Debug)]
pub enum ArenaError {
    Memfd(memfd::MemfdError),
    MmapFailed(io::Error),
    InvalidConfig(String),
}

impl From<memfd::MemfdError> for ArenaError {
    fn from(e: memfd::MemfdError) -> Self {
        ArenaError::Memfd(e)
    }
}

impl std::fmt::Display for ArenaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Memfd(e) => write!(f, "memfd: {e}"),
            Self::MmapFailed(e) => write!(f, "mmap failed: {e}"),
            Self::InvalidConfig(msg) => write!(f, "invalid config: {msg}"),
        }
    }
}

impl std::error::Error for ArenaError {}

// ── SharedArena ─────────────────────────────────────────────────

pub struct SharedArena {
    /// Pointer to the arena memfd mmap region.
    arena_base: NonNull<u8>,
    /// Total arena mmap size in bytes.
    arena_size: usize,
    /// Pointer to the states memfd mmap region.
    states_base: NonNull<PaddedSlotState>,
    /// Total states mmap size in bytes.
    states_size: usize,
    /// Number of bytes per slot (page-aligned).
    slot_size: usize,
    /// Number of slots.
    slot_count: usize,
    /// Whether to compute BLAKE3 on publish / verify on read.
    integrity_check: bool,
    /// Scan hint for try_acquire. Distributes slot usage evenly.
    /// Relaxed ordering: performance hint, not correctness invariant.
    /// Worst case of stale read: two threads start scanning from the
    /// same slot, slightly less efficient. The CAS on the slot state
    /// is the correctness mechanism.
    next_slot: AtomicUsize,
    /// Arena memfd — kept open for the arena's lifetime and accessible
    /// via `arena_fd()` for fd passing to the peer during setup.
    arena_fd: OwnedFd,
    /// States memfd — kept open for the arena's lifetime and accessible
    /// via `states_fd()` for fd passing to the peer during setup.
    states_fd: OwnedFd,
}

// SAFETY: SharedArena's pointers are to MAP_SHARED mmap regions backed
// by memfds. These regions are valid for the arena's lifetime (munmap
// in Drop). The states are atomics. Slot memory is reached only through
// raw pointer copies, never through a reference, so no thread of this
// process holds a claim on it that another's copy could break; which
// thread writes a slot is decided by the CAS on its state (one SlotGuard
// per slot). AtomicUsize for next_slot is Sync. OwnedFd is Send + Sync.
unsafe impl Send for SharedArena {}
// SAFETY: as for `Send`: every method takes `&self` and reaches the
// mappings through atomics (the states, the scan hint) or raw pointer
// copies of a slot one guard holds, so two threads sharing the arena
// never form conflicting references.
unsafe impl Sync for SharedArena {}

/// What an arena of `slot_count` slots of `slot_size` bytes occupies.
struct Layout {
    /// A slot's size, rounded up to whole pages.
    slot_size: usize,
    slot_count: usize,
    /// The arena mapping: every slot.
    arena_size: usize,
    /// The states mapping: one padded state per slot.
    states_size: usize,
}

impl Layout {
    /// The one rule for an arena's shape, whether this end makes the arena
    /// or imports the peer's: a slot index fits the `u16` and a length the
    /// `u32` a [`SharedMemRef`] carries them in.
    fn of(slot_size: usize, slot_count: usize) -> Result<Self, ArenaError> {
        if slot_size == 0 {
            return Err(ArenaError::InvalidConfig("slot_size must be > 0".into()));
        }
        if slot_count == 0 {
            return Err(ArenaError::InvalidConfig("slot_count must be > 0".into()));
        }
        if u16::try_from(slot_count).is_err() {
            return Err(ArenaError::InvalidConfig(format!("slot_count {slot_count} exceeds u16::MAX")));
        }
        let slot_size = memfd::page_align(slot_size);
        if u32::try_from(slot_size).is_err() {
            return Err(ArenaError::InvalidConfig(format!("page-aligned slot_size {slot_size} exceeds u32::MAX")));
        }
        let arena_size = slot_size
            .checked_mul(slot_count)
            .ok_or_else(|| ArenaError::InvalidConfig("arena size overflow".into()))?;
        let states_size = slot_count
            .checked_mul(core::mem::size_of::<PaddedSlotState>())
            .ok_or_else(|| ArenaError::InvalidConfig("states size overflow".into()))?;
        Ok(Self { slot_size, slot_count, arena_size, states_size })
    }
}

impl SharedArena {
    /// Map the two memfds of an arena laid out as `layout`.
    ///
    /// # Safety
    ///
    /// `arena_fd` and `states_fd` are memfds sealed against resizing, of
    /// `layout.arena_size` and `layout.states_size` bytes.
    unsafe fn map(
        layout: &Layout,
        arena_fd: OwnedFd,
        states_fd: OwnedFd,
        integrity_check: bool,
    ) -> Result<Self, ArenaError> {
        // SAFETY: the caller's: each fd is sealed and of the size mapped.
        let (arena_base, states_base) = unsafe {
            (
                memfd::map_shared(arena_fd.as_fd(), layout.arena_size)?,
                memfd::map_shared(states_fd.as_fd(), layout.states_size)?,
            )
        };
        #[expect(
            clippy::cast_ptr_alignment,
            reason = "a mapping starts on a page boundary, a multiple of the 64 bytes a state is aligned to"
        )]
        let states_base = states_base.cast::<PaddedSlotState>();
        Ok(Self {
            arena_base: NonNull::new(arena_base).expect("mmap returned null"),
            arena_size: layout.arena_size,
            states_base: NonNull::new(states_base).expect("mmap returned null"),
            states_size: layout.states_size,
            slot_size: layout.slot_size,
            slot_count: layout.slot_count,
            integrity_check,
            next_slot: AtomicUsize::new(0),
            arena_fd,
            states_fd,
        })
    }

    /// Pre-fault every page of the arena, so that no slot's first use
    /// waits for one. Takes time in proportion to the arena's size and
    /// contends for the process's address space: reached only through
    /// [`Self::make_resident_off_executor`], which keeps it off a thread
    /// that runs connections.
    fn make_resident(&self) {
        // SAFETY: arena_base is the arena's mapping of arena_size bytes,
        // mapped until this arena is dropped, which `&self` outlives.
        unsafe { memfd::make_resident(self.arena_base.as_ptr(), self.arena_size) };
    }

    /// [`Self::make_resident`] on a thread that may block, when called
    /// from an async runtime; on the calling thread otherwise. The arena
    /// is usable meanwhile: a slot written before its pages are resident
    /// faults them in itself.
    pub fn make_resident_off_executor(self: &std::sync::Arc<Self>) {
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                let arena = std::sync::Arc::clone(self);
                // Detached: the arena is kept alive until its pages are in.
                drop(runtime.spawn_blocking(move || arena.make_resident()));
            }
            Err(_) => self.make_resident(),
        }
    }

    /// Create a new arena with the given slot parameters. Its pages are
    /// not yet resident ([`Self::make_resident`]).
    ///
    /// `slot_size` is page-aligned upward. `slot_count` must be > 0 and <= 65535.
    pub fn create(
        slot_size: usize,
        slot_count: usize,
        integrity_check: bool,
    ) -> Result<Self, ArenaError> {
        let layout = Layout::of(slot_size, slot_count)?;
        let arena_fd = memfd::create_arena_memfd("ipc_arena", layout.arena_size as u64)?;
        let states_fd = memfd::create_arena_memfd("ipc_states", layout.states_size as u64)?;

        // SAFETY: each fd was just made a sealed memfd of the layout's size.
        let arena = unsafe { Self::map(&layout, arena_fd, states_fd, integrity_check)? };

        // Every slot starts FREE at generation 0, stored through its atomic.
        for slot in arena.states() {
            slot.state.store(pack(0, FREE), Ordering::Relaxed);
        }
        // Ensure initialization is visible before any reader attaches.
        core::sync::atomic::fence(Ordering::Release);
        Ok(arena)
    }

    /// Import an arena from received fds. Verifies seals and sizes.
    ///
    /// Called by the peer after receiving arena_fd and states_fd via
    /// sidechannel SCM_RIGHTS, and ArenaSetup metadata via the encrypted
    /// control channel.
    pub fn receive_and_import(
        arena_fd: OwnedFd,
        states_fd: OwnedFd,
        slot_size: usize,
        slot_count: usize,
        integrity_check: bool,
    ) -> Result<Self, ArenaError> {
        let layout = Layout::of(slot_size, slot_count)?;

        // Verify seals before mapping — prevents the owner from resizing
        // after we've mapped the region.
        memfd::verify_arena_seals(arena_fd.as_fd())?;
        memfd::verify_arena_seals(states_fd.as_fd())?;

        // Verify sizes match the ArenaSetup metadata.
        memfd::verify_fd_size(arena_fd.as_fd(), layout.arena_size as u64)?;
        memfd::verify_fd_size(states_fd.as_fd(), layout.states_size as u64)?;

        // SAFETY: each fd was verified sealed against resizing and of the
        // layout's size.
        unsafe { Self::map(&layout, arena_fd, states_fd, integrity_check) }
    }

    // ── Accessors ────────────────────────────────────────────────

    pub fn slot_size(&self) -> usize {
        self.slot_size
    }

    pub fn slot_count(&self) -> usize {
        self.slot_count
    }

    pub fn integrity_check(&self) -> bool {
        self.integrity_check
    }

    /// The arena memfd, for passing to the peer on the sidechannel.
    pub fn arena_fd(&self) -> BorrowedFd<'_> {
        self.arena_fd.as_fd()
    }

    /// The states memfd, for passing to the peer on the sidechannel.
    pub fn states_fd(&self) -> BorrowedFd<'_> {
        self.states_fd.as_fd()
    }

    /// Get the base pointer of the arena mmap region.
    /// Used by tests to verify zero-copy (pointer range assertions).
    pub fn arena_base_ptr(&self) -> *const u8 {
        self.arena_base.as_ptr()
    }

    /// Total arena mmap size in bytes.
    pub fn arena_size(&self) -> usize {
        self.arena_size
    }

    // ── Internal helpers ─────────────────────────────────────────

    fn states(&self) -> &[PaddedSlotState] {
        // SAFETY: states_base points to slot_count × PaddedSlotState entries
        // in a MAP_SHARED mmap region valid for the arena's lifetime.
        // PaddedSlotState contains AtomicU64 which has interior mutability,
        // so shared reference (&) with mutation through atomics is sound.
        unsafe {
            core::slice::from_raw_parts(
                self.states_base.as_ptr(),
                self.slot_count,
            )
        }
    }

    /// Return a raw pointer to the start of a slot's memory region.
    /// Caller is responsible for bounds and aliasing. Does NOT create
    /// a Rust reference — avoids asserting aliasing guarantees that
    /// cross-process MAP_SHARED cannot enforce.
    #[inline]
    fn slot_ptr(&self, slot: u16) -> *mut u8 {
        let offset = usize::from(slot) * self.slot_size;
        // SAFETY: slot < slot_count (every caller holds a guard of that
        // slot), so offset is within [0, arena_size) of the mapping.
        unsafe { self.arena_base.as_ptr().add(offset) }
    }

    // ── Writer API ───────────────────────────────────────────────

    /// Try to acquire a free slot for writing.
    ///
    /// Scans from a rotating hint to distribute slot usage evenly.
    /// Returns `None` if all slots are busy — the caller decides policy
    /// (drop frame, backpressure, spin). Never blocks.
    ///
    /// The returned `SlotGuard` provides write access to the slot's
    /// memory region via raw pointers. On drop without calling `release()`,
    /// the slot reverts to `FREE` with the same generation (rollback).
    #[inline]
    pub fn try_acquire(&self) -> Option<SlotGuard<'_>> {
        let start = self.next_slot.load(Ordering::Relaxed);

        for i in 0..self.slot_count {
            let idx = (start + i) % self.slot_count;
            let slot_state = &self.states()[idx];
            let current = slot_state.state.load(Ordering::Acquire);

            if unpack_state(current) != FREE {
                continue;
            }
            let generation = unpack_generation(current);
            // Strong CAS — no retry loop on same slot. On failure
            // (another writer grabbed it), try next slot.
            let acquired = slot_state.state.compare_exchange(
                current,
                pack(generation, ACQUIRED),
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            if acquired.is_ok() {
                // Advance hint past this slot for next acquire.
                self.next_slot.store((idx + 1) % self.slot_count, Ordering::Relaxed);
                let slot = u16::try_from(idx).expect("an arena holds at most u16::MAX slots (Layout::of)");
                return Some(SlotGuard { arena: self, slot, generation });
            }
        }

        // All slots busy.
        None
    }

    // ── Reader API ───────────────────────────────────────────────

    /// The content of the slot `shmref` names, as its reader is given it.
    ///
    /// With integrity off, the bytes where they lie
    /// ([`SlotData::Shared`]): nothing is copied, and `proved` is not
    /// touched. With integrity on, the bytes are copied into `proved`
    /// (whose contents are replaced, and whose allocation a caller keeps
    /// from one slot to the next) and the copy is proved against the
    /// ref's digest: what is returned is that copy
    /// ([`SlotData::Proved`]), so what was proved is what is read.
    ///
    /// Returns `None` for a ref [`Self::published`] refuses, and, with
    /// integrity on, for one carrying no digest or whose digest the copy
    /// does not match.
    ///
    /// The caller sends `SlotRelease` over the control channel when done,
    /// and the writer calls `return_slot()` on receipt.
    pub fn read<'a>(&'a self, shmref: &SharedMemRef, proved: &'a mut Vec<u8>) -> Option<SlotData<'a>> {
        let published = self.published(shmref)?;
        if !self.integrity_check {
            return Some(SlotData::Shared(published));
        }
        let digest = shmref.digest?;
        published.copy_to(proved);
        let copy: &'a [u8] = proved;
        (blake3::hash(copy).as_bytes() == &digest).then_some(SlotData::Proved(copy))
    }

    /// Validate a SharedMemRef against the arena state: where the bytes
    /// it names lie.
    ///
    /// Returns `None` if:
    /// - slot index is out of bounds
    /// - slot state is not IN_FLIGHT
    /// - generation doesn't match (stale/replayed SharedMemRef)
    /// - offset + length exceeds slot_size
    ///
    /// The ref's digest is not looked at: [`Self::read`] proves content.
    #[inline]
    pub fn published(&self, shmref: &SharedMemRef) -> Option<SlotBytes<'_>> {
        if shmref.slot as usize >= self.slot_count {
            return None;
        }

        let current = self.states()[shmref.slot as usize]
            .state
            .load(Ordering::Acquire);

        if unpack_state(current) != IN_FLIGHT {
            return None;
        }
        if unpack_generation(current) != shmref.generation {
            return None;
        }

        // Acquire fence pairs with writer's Release fence in release().
        // All payload writes by the writer are visible after this point.
        core::sync::atomic::fence(Ordering::Acquire);

        let offset = shmref.offset as usize;
        let length = shmref.length as usize;

        // Bounds check with overflow protection.
        if offset.saturating_add(length) > self.slot_size {
            return None;
        }

        let slot_base = shmref.slot as usize * self.slot_size;
        // SAFETY: slot < slot_count and offset + length <= slot_size (both
        // checked above), so the `length` bytes from `slot_base + offset`
        // are within the arena's mapping, which lives as long as `self`:
        // the view borrows `self`. No reference to the bytes is made.
        Some(unsafe {
            let start = NonNull::new_unchecked(self.arena_base.as_ptr().add(slot_base + offset));
            SlotBytes::new(start, length)
        })
    }

    /// Reclaim a slot after the reader is done. Called by the writer
    /// after receiving SlotRelease from the reader over the control channel.
    ///
    /// Returns `true` if the slot was successfully transitioned
    /// `IN_FLIGHT(N) → FREE(N+1)`. Returns `false` if the CAS fails
    /// (double return, stale release, or slot already reclaimed).
    #[inline]
    pub fn return_slot(&self, release: SlotRelease) -> bool {
        let idx = release.slot as usize;
        if idx >= self.slot_count {
            return false;
        }

        let expected = pack(release.generation, IN_FLIGHT);
        let desired = pack(release.generation.wrapping_add(1), FREE);

        self.states()[idx]
            .state
            .compare_exchange(expected, desired, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Force-reclaim all IN_FLIGHT slots. Called when the reader
    /// disconnects (socket EOF) to prevent permanent slot leaks.
    ///
    /// Each IN_FLIGHT(N) slot is transitioned to FREE(N+1).
    /// Best-effort CAS — if a slot was already transitioned by a
    /// concurrent return_slot(), the CAS harmlessly fails.
    pub fn reclaim_all_inflight(&self) {
        for i in 0..self.slot_count {
            let current = self.states()[i].state.load(Ordering::Acquire);
            if unpack_state(current) == IN_FLIGHT {
                let gen = unpack_generation(current);
                let desired = pack(gen.wrapping_add(1), FREE);
                let _ = self.states()[i].state.compare_exchange(
                    current,
                    desired,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
        }
    }
}

impl Drop for SharedArena {
    fn drop(&mut self) {
        // SAFETY: arena_base and states_base were obtained from mmap with
        // the exact sizes stored in arena_size and states_size. munmap
        // must be called with exactly the same pointer and length.
        unsafe {
            libc::munmap(self.arena_base.as_ptr().cast(), self.arena_size);
            libc::munmap(self.states_base.as_ptr().cast(), self.states_size);
        }
        // OwnedFd fields (arena_fd, states_fd) are dropped automatically,
        // closing the fds. The kernel keeps the shmem inode alive until all
        // mmaps are unmapped AND all fds are closed. Our munmap + fd close
        // is the full cleanup.
    }
}

// ── SlotGuard ───────────────────────────────────────────────────

/// RAII guard for exclusive write access to an arena slot.
///
/// Provides write access via raw pointer operations (`write_from_slice`,
/// `as_mut_ptr`) instead of `&mut [u8]` references. This avoids asserting
/// Rust aliasing guarantees that cross-process MAP_SHARED memory cannot
/// enforce. See module-level doc on the aliasing model.
///
/// On drop without calling `release()`: CAS rollback `ACQUIRED(N) → FREE(N)`
/// with the same generation (no SharedMemRef was sent, no stale reference
/// to invalidate).
///
/// On `release()`: CAS transition `ACQUIRED(N) → IN_FLIGHT(N)`, returns a
/// `SharedMemRef` for sending over the control channel. Consumes the guard
/// to prevent double-publish.
pub struct SlotGuard<'a> {
    arena: &'a SharedArena,
    slot: u16,
    generation: u32,
}

impl SlotGuard<'_> {
    /// Copy `src` into the slot at offset 0.
    ///
    /// Uses `ptr::copy_nonoverlapping` — no `&mut` reference is created,
    /// avoiding aliasing assertions on MAP_SHARED memory.
    ///
    /// # Panics
    ///
    /// Panics if `src.len()` exceeds slot_size.
    #[inline]
    pub fn write_from_slice(&mut self, src: &[u8]) {
        assert!(
            src.len() <= self.arena.slot_size,
            "write_from_slice: src.len() {} exceeds slot_size {}",
            src.len(),
            self.arena.slot_size,
        );
        let dst = self.arena.slot_ptr(self.slot);
        // SAFETY: dst is a valid mmap'd region of slot_size bytes.
        // src.len() <= slot_size (checked above). The regions do not
        // overlap (src is caller stack/heap, dst is mmap'd arena).
        // No &mut reference exists — we use raw pointer copy.
        unsafe {
            core::ptr::copy_nonoverlapping(src.as_ptr(), dst, src.len());
        }
    }

    /// Raw pointer for direct writes from capture backends that
    /// want to write directly into the arena (e.g., V4L2 USERPTR).
    ///
    /// The caller must not write beyond `slot_size` bytes from this pointer.
    #[inline]
    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.arena.slot_ptr(self.slot)
    }

    /// Slot size in bytes — convenience for callers that need to know
    /// the maximum writable extent.
    pub fn slot_size(&self) -> usize {
        self.arena.slot_size
    }

    #[inline]
    pub fn slot_index(&self) -> u16 {
        self.slot
    }

    #[inline]
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// Publish the slot: CAS `ACQUIRED(N) → IN_FLIGHT(N)`.
    ///
    /// Consumes the guard to prevent double-publish. Returns a
    /// `SharedMemRef` for sending over the control channel.
    ///
    /// `arena_id` identifies which arena on the connection (for multi-stream).
    /// `length` is the number of payload bytes written (must be ≤ slot_size).
    pub fn release(self, arena_id: u8, length: usize) -> SharedMemRef {
        assert!(
            length <= self.arena.slot_size,
            "release: length {length} exceeds slot_size {}",
            self.arena.slot_size,
        );

        let digest = self.arena.integrity_check.then(|| {
            // SAFETY: the slot's first `length` bytes are within the
            // arena's mapping (length <= slot_size, checked above), which
            // outlives this guard's borrow of the arena. The slot's start
            // is not null: it is an offset into a mapping.
            let written = unsafe { SlotBytes::new(NonNull::new_unchecked(self.arena.slot_ptr(self.slot)), length) };
            // Hashed through copies: the peer's process maps these bytes
            // writable too.
            written.digest()
        });

        // Release fence: all writes to the slot must be visible to
        // the reader before the state transitions to IN_FLIGHT.
        core::sync::atomic::fence(Ordering::Release);

        // CAS: ACQUIRED(N) → IN_FLIGHT(N).
        // The writer holds exclusive ACQUIRED — no other thread can hold
        // ACQUIRED for this slot. The CAS is for spec compliance (all
        // transitions are compare_exchange) and as a debug assertion
        // that the state is still ACQUIRED.
        let expected = pack(self.generation, ACQUIRED);
        let desired = pack(self.generation, IN_FLIGHT);
        let result = self.arena.states()[self.slot as usize]
            .state
            .compare_exchange(expected, desired, Ordering::AcqRel, Ordering::Acquire);
        assert!(
            result.is_ok(),
            "SlotGuard::release: CAS ACQUIRED→IN_FLIGHT failed; \
             expected 0x{expected:016x}, found 0x{:016x}. \
             State machine invariant violated — this is a bug.",
            result.unwrap_err(),
        );

        let shmref = SharedMemRef {
            arena_id,
            slot: self.slot,
            generation: self.generation,
            offset: 0,
            length: u32::try_from(length).expect("a slot's size fits a u32 (Layout::of)"),
            digest,
        };

        // Forget self to prevent Drop from rolling back to FREE.
        core::mem::forget(self);

        shmref
    }
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        // Rollback: CAS ACQUIRED(N) → FREE(N).
        // Generation is NOT incremented. No SharedMemRef was sent,
        // therefore no stale reference exists to invalidate.
        // CAS for spec compliance — all transitions are compare_exchange.
        let expected = pack(self.generation, ACQUIRED);
        let desired = pack(self.generation, FREE);
        let result = self.arena.states()[self.slot as usize]
            .state
            .compare_exchange(expected, desired, Ordering::AcqRel, Ordering::Acquire);
        if let Err(actual) = result {
            // This should never happen — the writer holds exclusive ACQUIRED.
            // If it does, the slot is leaked until reclaim_all_inflight on disconnect.
            // Log but do not panic — we are in Drop.
            tracing::error!(
                slot = self.slot,
                generation = self.generation,
                expected = format_args!("0x{expected:016x}"),
                actual = format_args!("0x{actual:016x}"),
                "SlotGuard::drop: CAS rollback failed — state corruption, slot leaked"
            );
        }
    }
}
