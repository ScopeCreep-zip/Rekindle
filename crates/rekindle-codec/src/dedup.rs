//! Gossip message deduplication cache and key extraction.
//!
//! Prevents infinite gossip forwarding loops and duplicate processing.
//! FIFO eviction when capacity is exceeded. Every envelope is keyed by
//! its sender-chosen message id ([`message_dedup_key`]): epidemic
//! broadcast suppresses copies of one message, never a deliberate
//! re-send of the same content.

use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::envelope::SignedEnvelope;

/// Truncated Blake3 hash of a `(community_id, sender, dedup_key)` tuple.
type DedupHash = u64;

/// FIFO dedup cache — returns true if a message was already seen.
///
/// Keyed by a Blake3-truncated 64-bit hash of
/// `(community_id, sender_pseudonym, dedup_key)` rather than the owned
/// tuple. At ~120 bytes/entry the tuple form grew into MB-scale
/// allocations under churn (10k msgs/community/day across many
/// communities); the hash is 8 bytes/entry — a ~15x footprint reduction
/// with identical observable behaviour — and turns the lookup from a
/// scan into a set probe.
///
/// Collision risk at 64 bits is birthday-bound at ~2^32 entries.
/// Production capacity is 1024, so the practical rate is far below
/// 1 in 2^48. A collision would drop one extra envelope, which the
/// three-path delivery model already absorbs.
///
/// This design came from `rekindle-gossip`, which forked this module
/// rather than reusing it and then optimised its copy;
/// `rekindle-transport` had a third copy that kept the tuple form and
/// scanned it linearly. Both now re-export this one.
#[derive(Debug, Clone)]
pub struct DedupCache {
    /// The ids in the order they were first seen, each with when it lapses.
    order: VecDeque<(DedupHash, Instant)>,
    entries: HashSet<DedupHash>,
    capacity: usize,
}

/// How long a message id is remembered. A copy can come long after the
/// first: a relay with no peer in reach holds a frame until its next
/// presence poll finds one. libp2p gossipsub remembers an id for a minute
/// (`duplicate_cache_time`) and iroh-gossip for ninety seconds
/// (`message_id_retention`), on meshes that hold nothing back.
pub const SEEN_FOR: Duration = Duration::from_mins(10);

impl DedupCache {
    /// A cache of at most `capacity` ids: the bound on its memory, whatever
    /// arrives within [`SEEN_FOR`].
    pub fn new(capacity: usize) -> Self {
        Self {
            order: VecDeque::with_capacity(capacity),
            entries: HashSet::with_capacity(capacity),
            capacity,
        }
    }

    /// Check if this message was already seen. If new, insert it.
    ///
    /// `now` is the caller's monotonic clock. An id is forgotten
    /// [`SEEN_FOR`] after it was first seen, here, before the check (as
    /// gossipsub's `TimeCache` expires on insert, with the time passed in as
    /// iroh-gossip's `TimeBoundCache` takes it); the oldest goes sooner when
    /// the cache is full.
    ///
    /// Returns `true` if **duplicate** (already in cache).
    /// Returns `false` if **new** (inserted into cache).
    pub fn check_and_insert(
        &mut self,
        community_id: &str,
        sender: &str,
        dedup_key: &str,
        now: Instant,
    ) -> bool {
        while let Some((lapsed, _)) = self.order.front().filter(|(_, until)| *until <= now) {
            self.entries.remove(lapsed);
            self.order.pop_front();
        }
        let hash = hash_dedup_tuple(community_id, sender, dedup_key);
        if self.entries.contains(&hash) {
            return true;
        }
        if self.entries.len() >= self.capacity {
            if let Some((oldest, _)) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
        // An instant too far ahead to add to lapses at once: the id is then
        // new again on its next sight, never remembered for ever.
        let lapses = now.checked_add(SEEN_FOR).unwrap_or(now);
        self.order.push_back((hash, lapses));
        self.entries.insert(hash);
        false
    }

    /// Remove all entries.
    pub fn clear(&mut self) {
        self.order.clear();
        self.entries.clear();
    }

    /// Current number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Hash a dedup tuple to its 64-bit cache key.
///
/// Each field is length-prefixed rather than delimited, so no choice of
/// field contents can make `("ab", "c")` hash as `("a", "bc")`. A
/// separator byte would be defeated by a field that legitimately
/// contains it; a length prefix cannot alias at all.
fn hash_dedup_tuple(community_id: &str, sender: &str, dedup_key: &str) -> DedupHash {
    let mut hasher = blake3::Hasher::new();
    for field in [community_id, sender, dedup_key] {
        hasher.update(&(field.len() as u64).to_le_bytes());
        hasher.update(field.as_bytes());
    }
    // A BLAKE3 digest is a `[u8; 32]`: its first eight bytes, by type.
    let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = *hasher.finalize().as_bytes();
    u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7])
}

/// The dedup key of a gossip envelope: its message id, hex-encoded.
///
/// The id is chosen by the sender per send, covered by the signature and
/// forwarded unchanged by relays, so every copy of one message shares it
/// while a re-send of identical bytes does not. Content-derived keys (a
/// hash of the payload, a time bucket) were used before and silently
/// dropped deliberate re-sends; the libp2p pubsub spec names the same
/// hazard for content-addressed ids. The sender pseudonym is supplied to
/// [`DedupCache::check_and_insert`] separately, so an id can never
/// collide across senders.
#[must_use]
pub fn message_dedup_key(signed: &SignedEnvelope) -> String {
    hex::encode(signed.message_id)
}

#[cfg(test)]
#[path = "dedup_tests.rs"]
mod tests;
