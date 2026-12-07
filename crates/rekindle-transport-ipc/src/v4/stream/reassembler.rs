//! ReorderRing-based per-stream chunk reassembly with Merkle content hash.
//!
//! No allocation per chunk: a chunk held out of order lies in the ring's
//! own slots, and a chunk delivered is handed to its taker, never
//! collected.
//!
//! Merkle aggregator: BLAKE3(digest_0 || digest_1 || ... || digest_N).
//! Content hash verification compares the aggregated root against the sender's hash.

use rekindle_transport_buff::{PublishError, ReorderRing};

use crate::v4::bulk::pool::PlaintextBuf;

/// A chunk payload with its pre-computed BLAKE3 digest.
/// The digest is computed on the rayon worker while data is L1-hot.
pub struct ChunkEntry {
    pub data: PlaintextBuf,
    pub digest: [u8; 32],
}

/// Why a chunk was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkRefused {
    /// The chunk lies beyond the reorder window: at or beyond `high`.
    OutsideWindow { chunk_index: u32, high: u64 },
    /// A chunk with this index was already taken: held, or delivered.
    Duplicate { chunk_index: u32 },
    /// The chunk's stream is not open and holds as many early chunks as
    /// allowed (`stream::inbound`).
    EarlyOverflow { chunk_index: u32 },
    /// The transfer's OPEN announced `chunks` chunks (`stream::inbound`);
    /// this chunk lies at or beyond that end.
    BeyondEnd { chunk_index: u32, chunks: u32 },
    /// The chunk is not the `expected` bytes its place in the transfer
    /// has: the announced chunk size, or for the last chunk the remainder.
    WrongLength { chunk_index: u32, expected: u32 },
    /// The chunk was sent before the OPEN (or RESUME) of the transfer now
    /// on its stream: it belongs to an earlier transfer.
    Stale { chunk_index: u32 },
    /// The chunk is one more of its transfer than the `limit` its sender
    /// was granted (`stream::flow_control`).
    BeyondCredit { chunk_index: u32, limit: u64 },
    /// The chunk is one more of the session than the `limit` its sender
    /// was granted.
    SessionOverrun { chunk_index: u32, limit: u64 },
}

impl ChunkRefused {
    /// The chunk the refusal names.
    #[must_use]
    pub fn chunk_index(self) -> u32 {
        match self {
            Self::OutsideWindow { chunk_index, .. }
            | Self::Duplicate { chunk_index }
            | Self::EarlyOverflow { chunk_index }
            | Self::BeyondEnd { chunk_index, .. }
            | Self::WrongLength { chunk_index, .. }
            | Self::Stale { chunk_index }
            | Self::BeyondCredit { chunk_index, .. }
            | Self::SessionOverrun { chunk_index, .. } => chunk_index,
        }
    }
}

/// How far a transfer's delivery got: what a resume continues from. The
/// digest aggregator travels with it, so a resumed transfer's content hash
/// and byte count cover the whole transfer, as the sender's do.
#[derive(Clone)]
pub struct Progress {
    /// Every chunk below this is delivered.
    pub next_chunk: u64,
    /// The bytes those chunks hold.
    pub bytes: u64,
    digests: blake3::Hasher,
}

impl Progress {
    /// Nothing delivered: a new transfer.
    #[must_use]
    pub fn start() -> Self {
        Self { next_chunk: 0, bytes: 0, digests: blake3::Hasher::new() }
    }

    /// The content hash of the chunks delivered (partial Merkle root).
    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        *self.digests.finalize().as_bytes()
    }
}

impl std::fmt::Debug for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Progress")
            .field("next_chunk", &self.next_chunk)
            .field("bytes", &self.bytes)
            .field("content_hash", &hex::encode(&self.content_hash()[..8]))
            .finish_non_exhaustive()
    }
}

pub struct Reassembler {
    ring: ReorderRing<ChunkEntry>,
    /// The first chunk index: 0, or the resume point.
    first: u64,
    delivered_bytes: u64,
    /// Merkle aggregator — feeds 32-byte per-chunk digests sequentially.
    /// The final hash is BLAKE3 over the concatenation of all chunk digests
    /// in delivery order. This matches the sender's computation.
    digest_aggregator: blake3::Hasher,
}

impl Reassembler {
    /// A reassembler continuing from `from` ([`Progress::start`] for a new
    /// transfer, a suspended transfer's progress for a resumed one),
    /// reordering within `window` (a power of two, the ReorderRing
    /// requirement).
    #[must_use]
    pub fn new(window: usize, from: Progress) -> Self {
        Self {
            ring: ReorderRing::new_with_base(window, from.next_chunk),
            first: from.next_chunk,
            delivered_bytes: from.bytes,
            digest_aggregator: from.digests,
        }
    }

    /// How far delivery got.
    #[must_use]
    pub fn progress(&self) -> Progress {
        Progress {
            next_chunk: self.ring.next_deliver(),
            bytes: self.delivered_bytes,
            digests: self.digest_aggregator.clone(),
        }
    }

    /// Insert a chunk with its digest. The chunks now deliverable, a
    /// contiguous run in index order, are each given to `deliver`: nothing
    /// is collected, so a chunk taken allocates nothing.
    ///
    /// # Errors
    ///
    /// `OutsideWindow` or `Duplicate`; the chunk is not taken and nothing
    /// is delivered.
    pub fn insert_with_digest(
        &mut self,
        chunk_index: u32,
        data: PlaintextBuf,
        digest: [u8; 32],
        mut deliver: impl FnMut(u32, PlaintextBuf),
    ) -> Result<(), ChunkRefused> {
        let seq = u64::from(chunk_index);
        // Below the delivered run: the sender repeated a chunk already
        // delivered. The transfer is intact.
        if seq < self.ring.next_deliver() {
            return Err(ChunkRefused::Duplicate { chunk_index });
        }
        let entry = ChunkEntry { data, digest };
        let Self { ring, delivered_bytes, digest_aggregator, .. } = self;
        let mut accept = |seq: u64, entry: ChunkEntry| {
            *delivered_bytes += entry.data.len() as u64;
            digest_aggregator.update(&entry.digest);
            let index = u32::try_from(seq).expect("ring sequences are chunk indices");
            deliver(index, entry.data);
        };
        // Fast path: in-order delivery when nothing is buffered.
        match ring.try_deliver_direct(seq, entry) {
            Ok(entry) => accept(seq, entry),
            Err(entry) => match ring.publish(seq, entry) {
                Ok(()) => {}
                Err(PublishError::Overflow { high, .. }) => return Err(ChunkRefused::OutsideWindow { chunk_index, high }),
                Err(PublishError::Occupied { .. }) => return Err(ChunkRefused::Duplicate { chunk_index }),
            },
        }
        ring.drain_contiguous(&mut accept);
        Ok(())
    }

    /// The next chunk index to deliver: every chunk below it is delivered.
    #[must_use]
    pub fn next_expected(&self) -> u64 {
        self.ring.next_deliver()
    }

    #[must_use]
    pub fn buffered_count(&self) -> usize {
        self.ring.stored_count()
    }

    /// The chunks held above [`Self::next_expected`], in index order.
    /// Scans the reorder window only while something is held.
    pub fn held(&self) -> impl Iterator<Item = u32> + '_ {
        let start = self.ring.next_deliver();
        let end = if self.ring.has_buffered() { self.ring.window_high() } else { start };
        (start..end).filter(|seq| self.ring.is_filled(*seq)).filter_map(|seq| u32::try_from(seq).ok())
    }

    /// The highest chunk index taken so far (delivered or held); `None`
    /// before any.
    #[must_use]
    pub fn highest_taken(&self) -> Option<u32> {
        let next = self.ring.next_deliver();
        let delivered = (next > self.first).then(|| u32::try_from(next - 1).ok()).flatten();
        self.held().last().max(delivered)
    }

    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.delivered_bytes
    }

    /// Whether chunks `..total_chunks` are all delivered.
    #[must_use]
    pub fn is_complete(&self, total_chunks: u32) -> bool {
        self.ring.next_deliver() >= u64::from(total_chunks) && !self.ring.has_buffered()
    }

    /// Verify the Merkle content hash against the sender's hash. Every
    /// transfer is verified: no value of the hash stands for "unknown".
    ///
    /// # Errors
    ///
    /// `Mismatch` with both roots.
    pub fn verify_content_hash(&self, expected: &[u8; 32]) -> Result<(), ContentHashError> {
        let computed = *self.digest_aggregator.finalize().as_bytes();
        if &computed == expected {
            Ok(())
        } else {
            tracing::error!(
                expected = %hex::encode(&expected[..8]),
                computed = %hex::encode(&computed[..8]),
                delivered_chunks = self.ring.next_deliver(),
                delivered_bytes = self.delivered_bytes,
                buffered = self.ring.stored_count(),
                "reassembler: CONTENT HASH MISMATCH"
            );
            Err(ContentHashError::Mismatch { expected: *expected, computed })
        }
    }
}

#[derive(Debug)]
pub enum ContentHashError {
    Mismatch {
        expected: [u8; 32],
        computed: [u8; 32],
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(byte: u8) -> (PlaintextBuf, [u8; 32]) {
        let data = vec![byte; 4];
        let digest = *blake3::hash(&data).as_bytes();
        (PlaintextBuf::Owned(data.into()), digest)
    }

    fn insert(r: &mut Reassembler, index: u32) -> Result<Vec<u32>, ChunkRefused> {
        let (data, digest) = chunk(u8::try_from(index).expect("a test's chunk index is a byte"));
        let mut delivered = Vec::new();
        r.insert_with_digest(index, data, digest, |delivered_index, _| delivered.push(delivered_index)).map(|()| delivered)
    }

    #[test]
    fn chunks_deliver_in_index_order() {
        let mut r = Reassembler::new(8, Progress::start());
        assert_eq!(insert(&mut r, 1), Ok(vec![]));
        assert_eq!(insert(&mut r, 0), Ok(vec![0, 1]));
        assert_eq!(insert(&mut r, 2), Ok(vec![2]));
        assert_eq!(r.next_expected(), 3);
        assert_eq!(r.total_bytes(), 12);
        assert!(r.is_complete(3));
    }

    #[test]
    fn a_chunk_outside_the_window_or_held_twice_is_refused() {
        let mut r = Reassembler::new(4, Progress::start());
        assert_eq!(insert(&mut r, 9), Err(ChunkRefused::OutsideWindow { chunk_index: 9, high: 4 }));
        assert_eq!(insert(&mut r, 2), Ok(vec![]));
        assert_eq!(insert(&mut r, 2), Err(ChunkRefused::Duplicate { chunk_index: 2 }));
    }

    #[test]
    fn a_chunk_repeated_after_its_delivery_is_a_duplicate() {
        let mut r = Reassembler::new(4, Progress::start());
        for index in 0..6 {
            assert_eq!(insert(&mut r, index), Ok(vec![index]));
        }
        // Delivered and still within a window's reach of the run, and
        // delivered long before it.
        for repeated in [5, 0] {
            assert_eq!(insert(&mut r, repeated), Err(ChunkRefused::Duplicate { chunk_index: repeated }));
        }
        assert_eq!((r.next_expected(), r.total_bytes()), (6, 24), "a repeat changes nothing");
    }

    #[test]
    fn a_resumed_transfer_continues_its_content_hash_and_byte_count() {
        let mut whole = Reassembler::new(8, Progress::start());
        for index in 0..4 {
            insert(&mut whole, index).unwrap();
        }
        let mut first = Reassembler::new(8, Progress::start());
        insert(&mut first, 0).unwrap();
        insert(&mut first, 1).unwrap();
        let suspended = first.progress();
        assert_eq!(suspended.next_chunk, 2);

        let mut resumed = Reassembler::new(8, suspended);
        assert_eq!(resumed.highest_taken(), None);
        assert_eq!(insert(&mut resumed, 2), Ok(vec![2]));
        assert_eq!(resumed.highest_taken(), Some(2));
        insert(&mut resumed, 3).unwrap();
        assert_eq!(resumed.total_bytes(), whole.total_bytes());
        assert_eq!(resumed.progress().content_hash(), whole.progress().content_hash());
        assert!(resumed.verify_content_hash(&whole.progress().content_hash()).is_ok());
    }

    #[test]
    fn held_names_the_chunks_above_the_delivered_run() {
        let mut r = Reassembler::new(16, Progress::start());
        for index in [0, 3, 4, 9] {
            insert(&mut r, index).unwrap();
        }
        assert_eq!(r.held().collect::<Vec<_>>(), [3, 4, 9]);
        assert_eq!(r.highest_taken(), Some(9));
        insert(&mut r, 1).unwrap();
        insert(&mut r, 2).unwrap();
        assert_eq!(r.held().collect::<Vec<_>>(), [9]);
        assert_eq!(r.next_expected(), 5);
    }
}
