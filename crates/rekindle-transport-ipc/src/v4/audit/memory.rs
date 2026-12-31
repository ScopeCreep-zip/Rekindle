//! What a process gives to its audit chains' queues, over all its
//! connections.
//!
//! Three queues of a connection grow with what its peer has yet to do:
//! the links held behind a missing one (`io::control_loop::audit_reorder`),
//! the link inputs kept to answer a gap (`audit::replay`), and the latest
//! links kept to compare a statement with (`audit::chain`). Each has a
//! limit of its own. [`AuditMemory`] is the limit of them all together, so
//! many connections at their limits do not add up to more than the process
//! means to spend.
//!
//! A queue takes from it through its [`Share`], for the entries it has
//! allocated, filled or not: the limit is one of memory. It asks before it
//! grows. The first [`OWN`] entries
//! of a queue are its own and are not counted: a connection can always hold
//! enough to see that a link is missing and ask for it, whatever the
//! others hold. They are bounded by the connections admitted
//! (`SessionConfig::max_connections`).
//!
//! While less than half is taken a queue takes what it asks for. Beyond
//! that it grows only up to an even part of the whole, so the queues that
//! came first cannot leave the others with nothing.

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use rekindle_transport_buff::window::KEPT;
use rekindle_transport_buff::CreditGuard;

/// The entries of a queue that are not counted: what a queue keeps room
/// for in any case.
pub const OWN: usize = KEPT;

/// The bytes a process gives its audit queues by default.
const DEFAULT_BYTES: NonZeroU64 = NonZeroU64::new(8 << 20).expect("eight mebibytes are not zero");

/// The bytes the audit queues of every connection may take together.
#[derive(Debug)]
pub struct AuditMemory {
    bytes: CreditGuard,
    /// The queues that share it.
    queues: AtomicU64,
}

impl AuditMemory {
    /// A limit of `bytes`, counted by the entries allocated.
    #[must_use]
    pub fn new(bytes: NonZeroU64) -> Arc<Self> {
        Arc::new(Self { bytes: CreditGuard::new(bytes.get()), queues: AtomicU64::new(0) })
    }

    /// Take `more` for a queue that will then hold `wanted`. What others
    /// take meanwhile can make the even part out of date; the limit itself
    /// is exact.
    fn take(&self, more: u64, wanted: u64) -> bool {
        let limit = self.bytes.ceiling();
        let ample = self.held().saturating_add(more) <= limit / 2;
        let even_part = limit / self.queues.load(Ordering::Relaxed).max(1);
        (ample || wanted <= even_part) && self.bytes.try_reserve(more)
    }

    /// The process's one limit, which every session counts against unless
    /// its configuration names another (`SessionConfig::audit_memory`).
    #[must_use]
    pub fn process() -> Arc<Self> {
        static PROCESS: OnceLock<Arc<AuditMemory>> = OnceLock::new();
        Arc::clone(PROCESS.get_or_init(|| Self::new(DEFAULT_BYTES)))
    }

    /// The bytes counted now.
    #[must_use]
    pub fn held(&self) -> u64 {
        self.bytes.inflight()
    }
}

/// What one queue has taken of an [`AuditMemory`]; given back when dropped.
#[derive(Debug)]
pub struct Share {
    memory: Arc<AuditMemory>,
    /// The size of one entry of the queue.
    entry: u64,
    /// The bytes counted for the queue.
    counted: u64,
}

impl Share {
    /// The share of a queue of `T`, which has taken nothing.
    #[must_use]
    pub fn of<T>(memory: &Arc<AuditMemory>) -> Self {
        let entry = u64::try_from(size_of::<T>()).expect("an entry's size fits in a u64");
        memory.queues.fetch_add(1, Ordering::Relaxed);
        Self { memory: Arc::clone(memory), entry, counted: 0 }
    }

    /// The bytes counted for a queue with a capacity of `entries`.
    fn bytes_of(&self, entries: usize) -> u64 {
        u64::try_from(entries.saturating_sub(OWN)).unwrap_or(u64::MAX).saturating_mul(self.entry)
    }

    /// Take what the queue needs to grow to a capacity of `entries`.
    /// `false`, and nothing taken, when the process has none left for it.
    #[must_use]
    pub fn grow_to(&mut self, entries: usize) -> bool {
        let wanted = self.bytes_of(entries);
        if wanted > self.counted {
            if !self.memory.take(wanted - self.counted, wanted) {
                return false;
            }
            self.counted = wanted;
        }
        true
    }

    /// The queue has shrunk to a capacity of `entries`: give back the rest.
    pub fn shrink_to(&mut self, entries: usize) {
        let wanted = self.bytes_of(entries);
        if wanted < self.counted {
            self.memory.bytes.release(self.counted - wanted);
            self.counted = wanted;
        }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.shrink_to(0);
        self.memory.queues.fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Room for `entries` of `[u8; 10]` beside what each queue owns.
    fn memory(entries: u64) -> Arc<AuditMemory> {
        AuditMemory::new(NonZeroU64::new(entries * 10).unwrap())
    }

    #[test]
    fn a_queues_own_entries_are_not_counted_and_the_rest_are() {
        let memory = memory(4);
        let mut share = Share::of::<[u8; 10]>(&memory);
        assert!(share.grow_to(OWN));
        assert_eq!(memory.held(), 0);
        assert!(share.grow_to(OWN + 3));
        assert_eq!(memory.held(), 30);
        share.shrink_to(OWN + 1);
        assert_eq!(memory.held(), 10);
        share.shrink_to(0);
        assert_eq!(memory.held(), 0);
    }

    #[test]
    fn queues_share_one_limit_and_each_keeps_its_own_entries() {
        let memory = memory(4);
        let mut one = Share::of::<[u8; 10]>(&memory);
        assert!(one.grow_to(OWN + 4), "alone, a queue may take all there is");
        let mut other = Share::of::<[u8; 10]>(&memory);
        assert!(!other.grow_to(OWN + 1), "the first took all there is");
        assert!(other.grow_to(OWN), "what is its own is never refused");
        assert_eq!(memory.held(), 40, "a refusal takes nothing");
        drop(one);
        assert_eq!(memory.held(), 0, "a queue gone gives back its share");
        assert!(other.grow_to(OWN + 4));
    }

    #[test]
    fn a_queue_that_comes_late_still_gets_an_even_part() {
        let memory = memory(100);
        let mut first = Share::of::<[u8; 10]>(&memory);
        let mut second = Share::of::<[u8; 10]>(&memory);
        // Half is given to whoever asks, and no more to a queue that
        // already has its even part.
        assert!(first.grow_to(OWN + 50));
        assert!(!first.grow_to(OWN + 51));
        assert!(second.grow_to(OWN + 50));
        assert_eq!(memory.held(), 1_000);
        assert!(!second.grow_to(OWN + 51));
    }
}
