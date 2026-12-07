//! The buffers bulk packets are sent from and received into.
//!
//! # The rule
//!
//! A connection's read task and write task never map, unmap or first touch
//! memory. Each of those takes a lock on the process's address space, held
//! by every other thread of the process that allocates or frees; an I/O
//! task that waits on it stops its whole connection, heartbeat included,
//! for as long as the rest of the process keeps it busy.
//!
//! So a pool has a fixed number of buffers of one fixed size, and:
//!
//! - a buffer is made, and every page of it touched, on the thread that
//!   builds the pool or on a bulk worker, never on an I/O task;
//! - a buffer handed out is resident: writing to it faults nothing in;
//! - a buffer is never given back to the allocator while its pool lives: a
//!   [`WireBuf`] dropped anywhere returns to the pool it came from;
//! - a pool with no buffer free makes its taker wait. That is the
//!   backpressure: the sender's application waits for the wire, and an
//!   unread packet holds the peer back through the socket.
//!
//! Buffers are made as they are first needed, up to the pool's count, so a
//! process that never moves bulk data holds none.
//!
//! # Whose memory
//!
//! A buffer is a mapping of its own ([`Region`]), not the allocator's: it
//! carries a transfer's plaintext, and on Linux it is kept out of core
//! dumps (`MADV_DONTDUMP`) and out of forked children (`MADV_DONTFORK`).
//! That advice is the kernel's record of a whole mapping, so it is sound
//! only on one nothing else shares or is later handed. Left out of a
//! child, a buffer is also never made copy-on-write by a fork, so a write
//! to it after one still faults nothing in.
//!
//! # Whose turn
//!
//! Every taker of a pool waits in one place, a task that awaits and a read
//! task alike, and a buffer that becomes free is handed to one of them
//! directly: it is never put back for whoever asks next while a taker that
//! may take it waits, so no later taker takes it first.
//!
//! Which one is decided by the class each taker carries and the pool's
//! [`Policy`] ([`super::class`]); within a class, takers are served in the
//! order they began to wait.
//!
//! # Two pools
//!
//! Sending and receiving draw on separate pools ([`super::BulkResources`]).
//! A sent buffer is free again when the peer has acknowledged its packet,
//! which this end learns by reading; a received one when the application
//! lets go of it. With one pool, buffers held for sending could leave the
//! read task none to read the acknowledgements into.

use std::alloc::{handle_alloc_error, Layout};
use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::mem::MaybeUninit;
use std::ops::{Deref, DerefMut, Range};
use std::pin::Pin;
use std::ptr::{self, NonNull};
use std::slice;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use bytes::Bytes;
use zeroize::Zeroize;

use super::class::{Class, Ledger, Policy, PolicyError};
use super::workers::Workers;

/// The stride at which a new buffer is written to make it resident: no
/// larger than any page size in use, so every page is touched.
const TOUCH_STRIDE: usize = 4096;

/// How many takers a pool has room to queue before its queues grow. A
/// taker is one transfer's dispatch or one connection's read task, so
/// this is far more than wait at once.
const TAKERS: usize = 1024;

/// What a pool is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolShape {
    /// The most buffers the pool ever holds.
    pub count: usize,
    /// The bytes of each.
    pub capacity: usize,
    /// How many are made by the thread that builds the pool; the rest
    /// are made on a worker as they are first needed.
    pub resident_at_start: usize,
    /// Whether a returned buffer's contents are wiped: it held plaintext.
    pub wipe: bool,
}

/// Why a pool cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolError {
    /// A pool holds at least one buffer of at least one byte.
    Empty,
    /// The policy cannot divide the pool's buffers.
    Policy(PolicyError),
}

impl std::fmt::Display for PoolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("a buffer pool holds at least one buffer of at least one byte"),
            Self::Policy(error) => write!(f, "buffer pool policy: {error}"),
        }
    }
}

impl std::error::Error for PoolError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Empty => None,
            Self::Policy(error) => Some(error),
        }
    }
}

/// A fixed set of resident buffers of one size.
#[derive(Clone)]
pub struct WireBufPool(Arc<Pool>);

struct Pool {
    turns: parking_lot::Mutex<Turns>,
    /// How many of the pool's buffers have not been made yet.
    unmade: AtomicUsize,
    /// Whether a worker is making one.
    making: AtomicBool,
    shape: PoolShape,
    workers: Workers,
    made: AtomicU64,
    taken: AtomicU64,
    waits: AtomicU64,
}

/// The free buffers and who waits for one.
///
/// Invariant: while `free` holds a buffer, no taker that may take one
/// ([`Ledger::may_take`]) waits without a grant. A freed buffer goes to
/// such a taker if one waits, and to `free` only if none does.
struct Turns {
    /// The buffers not in use: each resident, empty, of the pool's
    /// capacity.
    free: Vec<Region>,
    /// Every taker that waits or holds a grant it has not collected, by
    /// place.
    takers: Vec<Taker>,
    /// Places in `takers` not in use.
    vacant: Vec<usize>,
    /// Per class, the places of the takers that wait, longest first.
    waiting: [VecDeque<usize>; Class::ALL.len()],
    /// The buffers each class holds, grants not yet collected included,
    /// and whose turn is next.
    ledger: Ledger,
}

#[derive(Default)]
struct Taker {
    /// Woken when the taker is granted a buffer.
    waker: Option<Waker>,
    /// The buffer granted, until the taker collects it.
    granted: Option<Region>,
}

impl Turns {
    fn new(count: usize, ledger: Ledger) -> Self {
        Self {
            free: Vec::with_capacity(count),
            takers: Vec::with_capacity(TAKERS),
            vacant: Vec::with_capacity(TAKERS),
            waiting: std::array::from_fn(|_| VecDeque::with_capacity(TAKERS)),
            ledger,
        }
    }

    /// The class of a taker that waits and may take a buffer, if there is
    /// one: the class a buffer made now would serve.
    fn waiting_class(&self) -> Option<Class> {
        Class::ALL.into_iter().find(|class| self.ledger.may_take(*class) && !self.waiting[class.index()].is_empty())
    }

    /// A free buffer for a taker of `class` that has not waited, if there
    /// is one it may take: by the invariant, nobody it would pass waits.
    fn take_free(&mut self, class: Class) -> Option<Region> {
        if !self.ledger.may_take(class) {
            return None;
        }
        let buffer = self.free.pop()?;
        self.ledger.took(class);
        Some(buffer)
    }

    /// A place for a taker that begins to wait in `class`, woken by
    /// `waker`.
    fn wait(&mut self, class: Class, waker: Waker) -> usize {
        let taker = Taker { waker: Some(waker), granted: None };
        let place = if let Some(place) = self.vacant.pop() {
            self.takers[place] = taker;
            place
        } else {
            self.takers.push(taker);
            self.takers.len() - 1
        };
        let waiting = &mut self.waiting[class.index()];
        if waiting.is_empty() {
            self.ledger.rejoined(class);
        }
        waiting.push_back(place);
        place
    }

    /// A buffer no taker holds is free: grant it to the longest waiting
    /// taker of the class whose turn it is, whose waker is returned to be
    /// woken once the lock is let go; with none that may take it, it is
    /// free for whoever may next.
    fn grant(&mut self, buffer: Region) -> Option<Waker> {
        let waiting = &self.waiting;
        let Some(class) = self.ledger.next(|class| !waiting[class.index()].is_empty()) else {
            self.free.push(buffer);
            return None;
        };
        let place = self.waiting[class.index()].pop_front().expect("a class is served only while a taker of it waits");
        let taker = &mut self.takers[place];
        taker.granted = Some(buffer);
        taker.waker.take()
    }

    /// The taker at `place` waits no longer: its place is vacant, and a
    /// buffer it was granted and never collected is returned, held by
    /// nobody.
    fn leave(&mut self, class: Class, place: usize) -> Option<Region> {
        self.waiting[class.index()].retain(|waiting| *waiting != place);
        let taker = std::mem::take(&mut self.takers[place]);
        self.vacant.push(place);
        if taker.granted.is_some() {
            self.ledger.gave_back(class);
        }
        taker.granted
    }
}

/// A pool's use so far ([`WireBufPool::stats`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PoolStats {
    pub shape: PoolShape,
    pub policy: Policy,
    /// Buffers made so far, and how many of them are free now.
    pub made: u64,
    pub free: usize,
    /// Buffers handed out, and how often a taker found none free.
    pub taken: u64,
    pub waits: u64,
    /// Buffers held, and takers waiting for one, now: by class, in
    /// [`Class::ALL`] order.
    pub held: [usize; Class::ALL.len()],
    pub waiting: [usize; Class::ALL.len()],
}

/// One buffer's memory: a private anonymous mapping the pool makes, which
/// is unmapped only when whatever holds it last is dropped with its pool
/// (the module's "Whose memory").
///
/// Invariant: `base` is the start of a mapping of at least `capacity`
/// bytes that nothing else points into, readable and writable, and its
/// first `len` bytes are initialised. A region of no capacity maps
/// nothing.
struct Region {
    base: NonNull<u8>,
    capacity: usize,
    len: usize,
}

// SAFETY: a region owns its mapping outright, as a `Vec` owns its
// allocation: no other pointer into it exists, so it may be moved to
// another thread.
#[allow(unsafe_code)]
unsafe impl Send for Region {}
// SAFETY: what a shared reference to a region gives is its initialised
// contents as a `&[u8]`, which any number of threads may read.
#[allow(unsafe_code)]
unsafe impl Sync for Region {}

/// What the kernel is told of a buffer's mapping on Linux, and what a
/// refusal leaves undone.
#[cfg(target_os = "linux")]
const ADVICE: [(libc::c_int, &str); 2] =
    [(libc::MADV_DONTDUMP, "kept out of core dumps"), (libc::MADV_DONTFORK, "kept out of forked children")];

impl Region {
    /// A region of `capacity` bytes, empty, every page of it written once.
    /// Maps memory and faults all of it in: for the thread that builds a
    /// pool or a worker, never an I/O task.
    ///
    /// With no memory to map, the process ends as it does when an
    /// allocation fails: a pool cannot go on short of its count.
    #[allow(unsafe_code)]
    fn resident(capacity: usize) -> Self {
        // SAFETY: a new mapping at an address the kernel chooses, of no
        // file: no memory in use is touched. Checked for `MAP_FAILED`.
        let mapped = unsafe {
            libc::mmap(
                ptr::null_mut(),
                capacity,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
        if mapped == libc::MAP_FAILED {
            tracing::error!(capacity, error = %io::Error::last_os_error(), "buffer pool: no memory to map a buffer");
            handle_alloc_error(Layout::from_size_align(capacity, 1).unwrap_or(Layout::new::<u8>()));
        }
        #[cfg(target_os = "linux")]
        for (advice, undone) in ADVICE {
            // SAFETY: the range is the whole of the mapping just made.
            if unsafe { libc::madvise(mapped, capacity, advice) } != 0 {
                // The buffer serves as it is; what it lacks is said once,
                // where it is made.
                tracing::warn!(capacity, error = %io::Error::last_os_error(), undone, "buffer pool: a buffer's mapping was refused advice");
            }
        }
        let base = NonNull::new(mapped.cast::<u8>()).expect("the kernel places no mapping at address zero");
        let mut region = Self { base, capacity, len: 0 };
        for page in region.spare_capacity_mut().chunks_mut(TOUCH_STRIDE) {
            page[0].write(0);
        }
        region
    }

    fn room(&self) -> usize {
        self.capacity - self.len
    }

    /// What is left of the mapping after its contents.
    #[allow(unsafe_code)]
    fn spare_capacity_mut(&mut self) -> &mut [MaybeUninit<u8>] {
        // SAFETY: `len <= capacity`, so the range lies within the mapping
        // this region alone points into, borrowed mutably for as long as
        // the slice lives; `MaybeUninit` asks nothing of what is there.
        unsafe { slice::from_raw_parts_mut(self.base.as_ptr().add(self.len).cast(), self.room()) }
    }

    /// Take the first `written` bytes of the spare capacity as contents.
    ///
    /// # Safety
    ///
    /// Those bytes are initialised, and `written` is no more than
    /// [`Self::room`].
    #[allow(unsafe_code)]
    unsafe fn advance(&mut self, written: usize) {
        self.len += written;
    }

    /// Append `bytes`.
    ///
    /// # Panics
    ///
    /// When they do not fit.
    #[allow(unsafe_code)]
    fn extend_from_slice(&mut self, bytes: &[u8]) {
        let spare = &mut self.spare_capacity_mut()[..bytes.len()];
        // SAFETY: `spare` is `bytes.len()` writable bytes of this region's
        // mapping, which `bytes`, borrowed from elsewhere, cannot overlap.
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), spare.as_mut_ptr().cast::<u8>(), bytes.len()) };
        // SAFETY: the bytes just copied in.
        unsafe { self.advance(bytes.len()) };
    }

    /// Append `len` zero bytes.
    ///
    /// # Panics
    ///
    /// When they do not fit.
    #[allow(unsafe_code)]
    fn extend_zeroed(&mut self, len: usize) {
        for byte in &mut self.spare_capacity_mut()[..len] {
            byte.write(0);
        }
        // SAFETY: the bytes just written.
        unsafe { self.advance(len) };
    }

    /// Empty it: the mapping stays.
    fn clear(&mut self) {
        self.len = 0;
    }
}

/// A region that maps nothing: what is left in a buffer's place when its
/// memory goes back to the pool.
impl Default for Region {
    fn default() -> Self {
        Self { base: NonNull::dangling(), capacity: 0, len: 0 }
    }
}

impl Deref for Region {
    type Target = [u8];
    #[allow(unsafe_code)]
    fn deref(&self) -> &[u8] {
        // SAFETY: the first `len` bytes of the mapping are initialised and
        // nothing writes them while the region is borrowed.
        unsafe { slice::from_raw_parts(self.base.as_ptr(), self.len) }
    }
}

impl DerefMut for Region {
    #[allow(unsafe_code)]
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as `deref`, borrowed mutably.
        unsafe { slice::from_raw_parts_mut(self.base.as_ptr(), self.len) }
    }
}

impl Drop for Region {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if self.capacity == 0 {
            return;
        }
        // SAFETY: the mapping this region made, whole, which nothing else
        // points into; it is not used again.
        if unsafe { libc::munmap(self.base.as_ptr().cast(), self.capacity) } != 0 {
            tracing::warn!(capacity = self.capacity, error = %io::Error::last_os_error(), "buffer pool: a buffer's mapping was not unmapped");
        }
    }
}

impl WireBufPool {
    /// A pool of the buffers `shape` describes, divided among its takers
    /// as `policy` says, the buffers not resident at the start made on
    /// `workers`. Call it from a thread that may wait on the allocator:
    /// never an I/O task.
    ///
    /// # Errors
    ///
    /// When `shape` describes no buffer, or `policy` cannot divide them.
    pub fn new(workers: Workers, shape: PoolShape, policy: Policy) -> Result<Self, PoolError> {
        if shape.count == 0 || shape.capacity == 0 {
            return Err(PoolError::Empty);
        }
        let ledger = Ledger::new(shape.count, policy).map_err(PoolError::Policy)?;
        let pool = Self(Arc::new(Pool {
            turns: parking_lot::Mutex::new(Turns::new(shape.count, ledger)),
            unmade: AtomicUsize::new(shape.count),
            making: AtomicBool::new(false),
            shape,
            workers,
            made: AtomicU64::new(0),
            taken: AtomicU64::new(0),
            waits: AtomicU64::new(0),
        }));
        for _ in 0..shape.resident_at_start.min(shape.count) {
            pool.make_one();
        }
        Ok(pool)
    }

    /// The bytes each buffer holds.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.0.shape.capacity
    }

    /// The most buffers the pool will ever hold.
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.shape.count
    }

    #[must_use]
    pub fn stats(&self) -> PoolStats {
        let pool = &self.0;
        let turns = pool.turns.lock();
        PoolStats {
            shape: pool.shape,
            policy: turns.ledger.policy(),
            made: pool.made.load(Ordering::Relaxed),
            free: turns.free.len(),
            taken: pool.taken.load(Ordering::Relaxed),
            waits: pool.waits.load(Ordering::Relaxed),
            held: turns.ledger.held(),
            waiting: std::array::from_fn(|class| turns.waiting[class].len()),
        }
    }

    /// Make one of the buffers not yet made, if any is left to make.
    fn make_one(&self) {
        let pool = &self.0;
        if !super::update(&pool.unmade, |unmade| unmade.checked_sub(1)) {
            return;
        }
        let buffer = Region::resident(pool.shape.capacity);
        pool.made.fetch_add(1, Ordering::Relaxed);
        self.free(buffer, None);
    }

    /// A resident, empty buffer is free, let go of by a taker of
    /// `held_by` if any held it: to the taker whose turn it is, or to the
    /// free list. The one way a buffer becomes free.
    fn free(&self, buffer: Region, held_by: Option<Class>) {
        let woken = {
            let mut turns = self.0.turns.lock();
            if let Some(class) = held_by {
                turns.ledger.gave_back(class);
            }
            turns.grant(buffer)
        };
        // Woken with the lock let go: a waker may run anything.
        if let Some(waker) = woken {
            waker.wake();
        }
    }

    /// With some buffers not yet made, have a worker make one for a taker
    /// of `class`, in that class's turn for the workers.
    fn replenish(&self, class: Class) {
        let pool = &self.0;
        if pool.unmade.load(Ordering::Acquire) == 0 || pool.making.swap(true, Ordering::AcqRel) {
            return;
        }
        let this = self.clone();
        pool.workers.spawn(class, move || {
            this.make_one();
            this.0.making.store(false, Ordering::Release);
            // Granted already, with takers still waiting and more to make.
            let waiting = this.0.turns.lock().waiting_class();
            if let Some(class) = waiting {
                this.replenish(class);
            }
        });
    }

    /// `buffer`, out of the free list or a grant and counted as held by
    /// `class`, as what the taker holds.
    fn hand_out(&self, buffer: Region, class: Class) -> WireBuf {
        self.0.taken.fetch_add(1, Ordering::Relaxed);
        WireBuf { inner: buffer, class, pool: self.clone() }
    }

    fn fits(&self, len: usize) {
        let capacity = self.0.shape.capacity;
        assert!(len <= capacity, "a {len}-byte packet does not fit a {capacity}-byte buffer");
    }

    /// An empty buffer with room for `len` bytes, for a taker carrying
    /// `class`, waiting its turn for one (the module's "Whose turn").
    ///
    /// # Panics
    ///
    /// When `len` exceeds the pool's buffer size.
    pub fn acquire(&self, len: usize, class: Class) -> Acquire<'_> {
        self.fits(len);
        Acquire { pool: self, class, place: None }
    }

    /// An empty buffer with room for `len` bytes, for a taker carrying
    /// `class`, or `None` when none is free that it may take. None is
    /// while a taker that may take one waits: this never takes a buffer
    /// ahead of one.
    ///
    /// # Panics
    ///
    /// When `len` exceeds the pool's buffer size.
    #[must_use]
    pub fn try_acquire(&self, len: usize, class: Class) -> Option<WireBuf> {
        self.fits(len);
        let buffer = self.0.turns.lock().take_free(class);
        if buffer.is_none() {
            self.replenish(class);
        }
        buffer.map(|buffer| self.hand_out(buffer, class))
    }

    fn release(&self, mut buffer: Region, class: Class) {
        if self.0.shape.wipe {
            buffer.zeroize();
        }
        buffer.clear();
        self.free(buffer, Some(class));
    }
}

/// A taker's wait for its turn ([`WireBufPool::acquire`]): not yet asked,
/// then waiting in a place, then granted, then collected. Dropped before
/// its turn comes, it leaves the wait; dropped holding a grant it never
/// collected, the buffer goes to the next taker.
#[must_use = "a wait for a buffer does nothing until it is polled"]
pub struct Acquire<'pool> {
    pool: &'pool WireBufPool,
    class: Class,
    /// The taker's place in the pool's wait, while it waits or holds a
    /// grant.
    place: Option<usize>,
}

impl Future for Acquire<'_> {
    type Output = WireBuf;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<WireBuf> {
        let pool = self.pool;
        let class = self.class;
        let mut turns = pool.0.turns.lock();
        let Some(place) = self.place else {
            if let Some(buffer) = turns.take_free(class) {
                drop(turns);
                return Poll::Ready(pool.hand_out(buffer, class));
            }
            self.place = Some(turns.wait(class, cx.waker().clone()));
            drop(turns);
            pool.0.waits.fetch_add(1, Ordering::Relaxed);
            pool.replenish(class);
            return Poll::Pending;
        };
        let taker = &mut turns.takers[place];
        if let Some(buffer) = taker.granted.take() {
            turns.vacant.push(place);
            drop(turns);
            self.place = None;
            Poll::Ready(pool.hand_out(buffer, class))
        } else {
            if !taker.waker.as_ref().is_some_and(|waker| waker.will_wake(cx.waker())) {
                taker.waker = Some(cx.waker().clone());
            }
            Poll::Pending
        }
    }
}

impl Drop for Acquire<'_> {
    fn drop(&mut self) {
        if let Some(place) = self.place.take() {
            let uncollected = self.pool.0.turns.lock().leave(self.class, place);
            if let Some(buffer) = uncollected {
                self.pool.free(buffer, None);
            }
        }
    }
}

impl std::fmt::Debug for WireBufPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.stats().fmt(f)
    }
}

/// A buffer of a [`WireBufPool`], empty when taken. It returns to its pool
/// when dropped, on whichever thread drops it.
///
/// It is filled within the room its pool made resident and never beyond:
/// its memory is a mapping of fixed size, so whoever holds it, an I/O
/// task included, allocates nothing through it. What is in it is a slice
/// ([`Deref`], [`DerefMut`]); it is filled by appending
/// ([`Self::extend_from_slice`], [`Self::extend_zeroed`]) or by a read
/// into what is left of it ([`Self::spare_capacity_mut`],
/// [`Self::advance`]).
pub struct WireBuf {
    inner: Region,
    /// The class of the taker it is held for.
    class: Class,
    pool: WireBufPool,
}

impl WireBuf {
    /// How many more bytes fit.
    #[must_use]
    pub fn room(&self) -> usize {
        self.inner.room()
    }

    /// The room for `more` bytes, which the buffer was taken with.
    ///
    /// # Panics
    ///
    /// When they do not fit: a pooled buffer is not grown.
    fn has_room_for(&self, more: usize) {
        let room = self.room();
        assert!(more <= room, "{more} bytes do not fit a pooled buffer with {room} left");
    }

    /// Append `bytes`.
    ///
    /// # Panics
    ///
    /// When they do not fit.
    pub fn extend_from_slice(&mut self, bytes: &[u8]) {
        self.has_room_for(bytes.len());
        self.inner.extend_from_slice(bytes);
    }

    /// Append `len` zero bytes: room for what is written there later.
    ///
    /// # Panics
    ///
    /// When they do not fit.
    pub fn extend_zeroed(&mut self, len: usize) {
        self.has_room_for(len);
        self.inner.extend_zeroed(len);
    }

    /// What is left of the buffer after its contents, to be written by a
    /// read; [`Self::advance`] then takes what was written as contents.
    pub fn spare_capacity_mut(&mut self) -> &mut [MaybeUninit<u8>] {
        self.inner.spare_capacity_mut()
    }

    /// Take the first `written` bytes of the spare capacity as contents.
    ///
    /// # Safety
    ///
    /// Those bytes were written since [`Self::spare_capacity_mut`] gave
    /// them out, and `written` is no more than it gave.
    #[allow(unsafe_code)]
    pub unsafe fn advance(&mut self, written: usize) {
        // SAFETY: the caller's: the bytes are initialised and within the
        // room.
        unsafe { self.inner.advance(written) };
    }
}

impl Deref for WireBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.inner
    }
}

impl DerefMut for WireBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.inner
    }
}

/// Appending byte by byte or from a slice's iterator, as a `Vec<u8>` is
/// appended to: what seals a packet in place appends its tag to either.
impl<'a> Extend<&'a u8> for WireBuf {
    fn extend<I: IntoIterator<Item = &'a u8>>(&mut self, bytes: I) {
        for byte in bytes {
            self.extend_from_slice(slice::from_ref(byte));
        }
    }
}

impl AsRef<[u8]> for WireBuf {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl Drop for WireBuf {
    fn drop(&mut self) {
        // What is left in its place maps nothing.
        let buffer = std::mem::take(&mut self.inner);
        self.pool.release(buffer, self.class);
    }
}

/// A transfer chunk's plaintext: the part of its packet's pooled buffer
/// the chunk was decrypted in. The read task received the packet's body
/// into the buffer and a worker opened it there, so the bytes an
/// application reads were written once, by the kernel, and transformed in
/// place. The buffer returns to its pool when this is dropped.
pub struct PooledPlaintext {
    buf: WireBuf,
    plaintext: Range<usize>,
}

impl PooledPlaintext {
    /// The plaintext at `plaintext` within `buf`.
    ///
    /// # Panics
    ///
    /// When `plaintext` is not within `buf`.
    #[must_use]
    pub fn new(buf: WireBuf, plaintext: Range<usize>) -> Self {
        assert!(plaintext.start <= plaintext.end && plaintext.end <= buf.len(), "the plaintext lies within its buffer");
        Self { buf, plaintext }
    }
}

impl Deref for PooledPlaintext {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.buf[self.plaintext.clone()]
    }
}

/// A chunk's plaintext as the reassembly, the delivery and the application
/// hold it: in the pooled buffer it was received into, or as a view of the
/// buffer of a frame opened on the read task. Either is a slice
/// ([`Deref`]); dropping it returns a pooled buffer to its pool and lets a
/// frame's buffer go.
pub enum PlaintextBuf {
    /// Opened by a worker in its pooled buffer.
    Pooled(PooledPlaintext),
    /// An inline frame's decrypted buffer, shared, not copied.
    Owned(Bytes),
}

impl Deref for PlaintextBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Pooled(pooled) => pooled,
            Self::Owned(bytes) => bytes,
        }
    }
}

impl AsRef<[u8]> for PlaintextBuf {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl PlaintextBuf {
    /// The same bytes in a buffer no pool waits for: a copy of a pooled
    /// chunk, whose buffer returns to its pool; an inline frame's buffer as
    /// it is. For a chunk that is to be kept for an unbounded time, which
    /// must not keep the read task from its next buffer.
    #[must_use]
    pub fn detached(self) -> Self {
        match self {
            Self::Pooled(pooled) => Self::Owned(Bytes::copy_from_slice(&pooled)),
            owned @ Self::Owned(_) => owned,
        }
    }
}

static_assertions::assert_impl_all!(WireBuf: Send);
static_assertions::assert_impl_all!(PlaintextBuf: Send);
static_assertions::assert_impl_all!(WireBufPool: Send, Sync);
static_assertions::assert_impl_all!(Acquire<'static>: Send);

/// A pool of `count` 64-byte buffers, all made, on one worker of its own.
#[cfg(test)]
pub(crate) fn test_pool(count: usize, policy: Policy) -> WireBufPool {
    let threads = rayon::ThreadPoolBuilder::new().num_threads(1).build().expect("a one-thread pool");
    let workers = Workers::new(Arc::new(threads), Policy::default()).expect("the default policy divides one thread");
    let shape = PoolShape { count, capacity: 64, resident_at_start: count, wipe: false };
    WireBufPool::new(workers, shape, policy).expect("the test's policy divides its pool")
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use super::*;
    use crate::v4::bulk::class::{Bound, Share};
    use crate::v4::io::wake::ReadWake;

    fn workers() -> Workers {
        let threads = rayon::ThreadPoolBuilder::new().num_threads(1).build().expect("a one-thread pool");
        Workers::new(Arc::new(threads), Policy::default()).expect("the default policy divides one thread")
    }

    fn shaped(count: usize, resident_at_start: usize, wipe: bool) -> WireBufPool {
        let shape = PoolShape { count, capacity: 64, resident_at_start, wipe };
        WireBufPool::new(workers(), shape, Policy::default()).expect("a pool")
    }

    fn reserving(realtime: usize) -> Policy {
        Policy { realtime: Bound { reserved: realtime, limit: None }, ..Policy::default() }
    }

    /// A pool of one buffer, made, and that buffer held for the class
    /// that has no pass, so every weighted class starts level.
    fn one_held() -> (WireBufPool, WireBuf) {
        let pool = test_pool(1, Policy::default());
        let held = pool.try_acquire(64, Class::Realtime).expect("the one buffer is free");
        (pool, held)
    }

    fn pending(turn: &mut Pin<Box<Acquire<'_>>>) -> bool {
        turn.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending()
    }

    fn granted(turn: &mut Pin<Box<Acquire<'_>>>) -> Option<WireBuf> {
        match turn.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(buffer) => Some(buffer),
            Poll::Pending => None,
        }
    }

    type Takers<'pool> = Vec<(Class, Pin<Box<Acquire<'pool>>>)>;

    /// `each` takers of every class in `classes`, all waiting on `pool`,
    /// queued class by class in the order given.
    fn waiting<'pool>(pool: &'pool WireBufPool, classes: &[Class], each: usize) -> Takers<'pool> {
        let mut takers = Vec::new();
        for _ in 0..each {
            for class in classes {
                let mut turn = Box::pin(pool.acquire(64, *class));
                assert!(pending(&mut turn));
                takers.push((*class, turn));
            }
        }
        takers
    }

    /// The one taker of `takers` that holds a grant, taken out of them:
    /// its class and its buffer.
    fn serve_one(takers: &mut Takers<'_>) -> (Class, WireBuf) {
        let (at, buffer) = takers
            .iter_mut()
            .enumerate()
            .find_map(|(at, (_, turn))| granted(turn).map(|buffer| (at, buffer)))
            .expect("a freed buffer is granted to a waiting taker");
        let (class, _) = takers.remove(at);
        (class, buffer)
    }

    /// The classes of the next `grants` takers served, one buffer passing
    /// from each to the next as it lets go.
    fn order_served(held: WireBuf, mut takers: Takers<'_>, grants: usize) -> Vec<Class> {
        let mut served = Vec::new();
        let mut holding = held;
        for _ in 0..grants {
            drop(holding);
            let class;
            (class, holding) = serve_one(&mut takers);
            served.push(class);
        }
        served
    }

    #[test]
    fn a_buffer_returns_to_its_pool_as_the_same_allocation() {
        let (pool, mut first) = one_held();
        first.extend_from_slice(&[7; 64]);
        assert_eq!(first.room(), 0);
        let address = first.as_ptr();
        assert!(pool.try_acquire(1, Class::Bulk).is_none(), "the pool's one buffer is taken");
        drop(first);

        let again = pool.try_acquire(64, Class::Bulk).expect("it is free again");
        assert_eq!(again.as_ptr(), address);
        assert!(again.is_empty(), "a buffer is empty when taken");
        assert_eq!(pool.stats().made, 1);
    }

    #[test]
    fn a_pool_that_held_plaintext_hands_none_of_it_on() {
        let pool = shaped(1, 1, true);
        let mut held = pool.try_acquire(64, Class::Bulk).expect("free");
        held.extend_from_slice(&[0xAA; 64]);
        drop(held);

        let mut again = pool.try_acquire(64, Class::Bulk).expect("free again");
        // SAFETY: the 64 bytes were initialised by the first holder and
        // wiped on its return; reading them is what the test is for.
        #[allow(unsafe_code)]
        unsafe {
            again.advance(64);
        }
        assert_eq!(&again[..], &[0; 64]);
    }

    /// A pooled buffer is filled within its room and never grown: what
    /// does not fit is a bug where it is appended, on whatever thread.
    #[test]
    #[should_panic(expected = "do not fit a pooled buffer")]
    fn appending_beyond_a_pooled_buffers_room_is_refused() {
        let (_pool, mut held) = one_held();
        held.extend_zeroed(60);
        held.extend(&[1u8; 4]);
        assert_eq!((held.len(), held.room()), (64, 0));
        held.extend_from_slice(&[0]);
    }

    /// The kernel's own record of the mapping a buffer lies in
    /// (`/proc/self/smaps`, `VmFlags`): `dd`, left out of a core dump, and
    /// `dc`, not copied to a forked child. A buffer of the allocator's
    /// would lie in the heap's mapping, which has neither.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_buffer_is_a_mapping_kept_out_of_core_dumps_and_forked_children() {
        let (_pool, held) = one_held();
        let address = held.as_ptr().addr();

        let mappings = std::fs::read_to_string("/proc/self/smaps").expect("the process's mappings");
        let mut within = false;
        let flags = mappings
            .lines()
            .find_map(|line| {
                if let Some(flags) = line.strip_prefix("VmFlags:") {
                    return within.then_some(flags);
                }
                let bounds = line.split_whitespace().next().and_then(|range| range.split_once('-'));
                if let Some((Ok(low), Ok(high))) =
                    bounds.map(|(low, high)| (usize::from_str_radix(low, 16), usize::from_str_radix(high, 16)))
                {
                    within = (low..high).contains(&address);
                }
                None
            })
            .expect("the buffer lies in a mapping the kernel lists");
        let flags: Vec<&str> = flags.split_whitespace().collect();
        assert!(flags.contains(&"dd"), "left out of a core dump: {flags:?}");
        assert!(flags.contains(&"dc"), "not copied to a forked child: {flags:?}");
    }

    #[test]
    fn buffers_beyond_the_first_are_made_on_a_worker_as_they_are_needed() {
        let pool = shaped(3, 0, false);
        assert_eq!(pool.stats().made, 0, "none is made until one is needed");

        let runtime = tokio::runtime::Builder::new_current_thread().build().expect("a runtime");
        let held: Vec<WireBuf> = runtime.block_on(async {
            let mut held = Vec::new();
            for _ in 0..3 {
                held.push(pool.acquire(64, Class::Bulk).await);
            }
            held
        });
        let stats = pool.stats();
        assert_eq!((stats.made, stats.free, stats.taken, stats.held), (3, 0, 3, [0, 0, 3, 0]));
        assert!(pool.try_acquire(1, Class::Bulk).is_none(), "the pool never holds more than its count");
        drop(held);
        assert_eq!(pool.stats().free, 3);
    }

    #[test]
    fn a_pool_of_no_buffer_and_a_policy_that_cannot_divide_one_are_refused() {
        let shape = PoolShape { count: 0, capacity: 64, resident_at_start: 0, wipe: false };
        assert_eq!(WireBufPool::new(workers(), shape, Policy::default()).err(), Some(PoolError::Empty));
        let shape = PoolShape { count: 2, ..shape };
        assert!(matches!(WireBufPool::new(workers(), shape, reserving(2)).err(), Some(PoolError::Policy(_))));
    }

    #[test]
    fn a_taker_waits_for_a_buffer_to_come_back() {
        let (pool, held) = one_held();
        let mut turn = Box::pin(pool.acquire(64, Class::Bulk));
        assert!(pending(&mut turn), "nothing is free while the one buffer is held");
        assert_eq!(pool.stats().waiting, [0, 0, 1, 0]);
        drop(held);
        let buffer = granted(&mut turn);
        assert!(buffer.is_some(), "the returned buffer goes to the waiter");
        let stats = pool.stats();
        assert_eq!((stats.waits, stats.waiting, stats.held), (1, [0; 4], [0, 0, 1, 0]));
    }

    #[test]
    fn within_a_class_takers_are_served_in_the_order_they_began_to_wait() {
        let (pool, held) = one_held();
        let wakes = [ReadWake::new().unwrap(), ReadWake::new().unwrap()];
        let [first_waker, second_waker] = wakes.each_ref().map(|wake| {
            wake.want(true);
            Waker::from(Arc::clone(wake))
        });
        let (mut first, mut second) = (std::pin::pin!(pool.acquire(64, Class::Bulk)), std::pin::pin!(pool.acquire(64, Class::Bulk)));
        assert!(first.as_mut().poll(&mut Context::from_waker(&first_waker)).is_pending());
        assert!(second.as_mut().poll(&mut Context::from_waker(&second_waker)).is_pending());

        drop(held);
        assert!(wakes[0].is_raised());
        assert!(!wakes[1].is_raised(), "one buffer freed, one taker woken");
        assert!(pool.try_acquire(64, Class::Bulk).is_none(), "a newcomer does not take what a waiting taker was granted");
        assert!(second.as_mut().poll(&mut Context::from_waker(&second_waker)).is_pending(), "nor does a later waiter");

        let Poll::Ready(buffer) = first.as_mut().poll(&mut Context::from_waker(&first_waker)) else {
            panic!("the buffer was granted to the first taker");
        };
        drop(buffer);
        assert!(wakes[1].is_raised(), "the next freed buffer wakes the next in line");
        assert!(second.as_mut().poll(&mut Context::from_waker(&second_waker)).is_ready());
    }

    #[test]
    fn traffic_with_a_deadline_is_served_before_everything_else_however_late_it_came() {
        let (pool, held) = one_held();
        let mut takers = waiting(&pool, &[Class::Interactive, Class::Bulk, Class::Background], 2);
        takers.extend(waiting(&pool, &[Class::Realtime], 3));
        let served = order_served(held, takers, 4);
        assert_eq!(served, [Class::Realtime, Class::Realtime, Class::Realtime, Class::Interactive]);
    }

    #[test]
    fn the_weighted_classes_share_buffers_by_the_pools_policy() {
        let (pool, held) = one_held();
        let takers = waiting(&pool, &[Class::Background, Class::Bulk, Class::Interactive], 13);
        let served = order_served(held, takers, 13);
        let count = |class| served.iter().filter(|served| **served == class).count();
        assert_eq!((count(Class::Interactive), count(Class::Bulk), count(Class::Background)), (8, 4, 1));

        let policy = Policy { interactive: Share::of_weight(1), bulk: Share::of_weight(3), ..Policy::default() };
        let pool = test_pool(1, policy);
        let held = pool.try_acquire(64, Class::Realtime).expect("free");
        let takers = waiting(&pool, &[Class::Interactive, Class::Bulk, Class::Background], 10);
        let served = order_served(held, takers, 10);
        let count = |class| served.iter().filter(|served| **served == class).count();
        assert_eq!((count(Class::Interactive), count(Class::Bulk), count(Class::Background)), (2, 6, 2));
    }

    #[test]
    fn a_taker_that_stops_waiting_passes_its_turn_on() {
        let (pool, held) = one_held();
        {
            let mut gone = Box::pin(pool.acquire(64, Class::Bulk));
            assert!(pending(&mut gone));
        }
        assert_eq!(pool.stats().waiting, [0; 4]);
        let mut next = Box::pin(pool.acquire(64, Class::Bulk));
        assert!(pending(&mut next));
        drop(held);
        assert!(granted(&mut next).is_some(), "the buffer is not stranded on a taker that left");
    }

    #[test]
    fn a_grant_never_collected_goes_to_the_next_taker() {
        let (pool, held) = one_held();
        let mut first = Box::pin(pool.acquire(64, Class::Bulk));
        let mut second = Box::pin(pool.acquire(64, Class::Bulk));
        assert!(pending(&mut first) && pending(&mut second));
        drop(held);
        // Granted to the first, which leaves without polling again.
        drop(first);
        let passed_on = granted(&mut second);
        assert!(passed_on.is_some());
        let stats = pool.stats();
        assert_eq!((stats.free, stats.held), (0, [0, 0, 1, 0]));
    }

    #[test]
    fn buffers_reserved_to_a_class_are_held_for_it_alone() {
        let pool = test_pool(3, reserving(1));
        let first = pool.try_acquire(64, Class::Bulk).expect("two buffers are shared");
        let second = pool.try_acquire(64, Class::Interactive).expect("two buffers are shared");
        assert!(pool.try_acquire(64, Class::Background).is_none(), "the third is reserved");
        let mut waiting = Box::pin(pool.acquire(64, Class::Bulk));
        assert!(pending(&mut waiting), "though a buffer is free");
        assert_eq!(pool.stats().free, 1);

        let realtime = pool.try_acquire(64, Class::Realtime).expect("its reserved buffer is free");
        drop(realtime);
        assert!(pending(&mut waiting), "a reserved buffer returned is reserved still");

        drop(first);
        let third = granted(&mut waiting);
        assert!(third.is_some(), "a shared buffer returned goes to the one waiting");
        drop(second);
        assert_eq!(pool.stats().free, 2);
    }

    #[test]
    fn a_class_holds_no_more_buffers_than_its_limit() {
        let bulk = Share { bound: Bound { reserved: 0, limit: NonZeroUsize::new(1) }, ..Share::of_weight(4) };
        let pool = test_pool(3, Policy { bulk, ..Policy::default() });
        let held = pool.try_acquire(64, Class::Bulk).expect("within its limit");
        let mut waiting = Box::pin(pool.acquire(64, Class::Bulk));
        assert!(pending(&mut waiting), "though two buffers are free");
        assert!(pool.try_acquire(64, Class::Interactive).is_some(), "which another class takes");
        drop(held);
        assert!(granted(&mut waiting).is_some(), "its own buffer returned is within its limit again");
    }

    #[test]
    fn a_free_buffer_is_taken_at_once_when_nobody_waits() {
        let pool = test_pool(1, Policy::default());
        let mut turn = Box::pin(pool.acquire(64, Class::Background));
        assert!(granted(&mut turn).is_some());
        assert_eq!(pool.stats().waits, 0);
    }

    #[test]
    #[should_panic(expected = "does not fit")]
    fn a_packet_larger_than_a_buffer_is_refused() {
        let pool = test_pool(1, Policy::default());
        let _ = pool.try_acquire(65, Class::Bulk);
    }
}
