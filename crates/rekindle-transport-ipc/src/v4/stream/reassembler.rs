//! Per-stream chunk reassembly over a `ReorderWindow`, with a Merkle
//! content hash.
//!
//! A chunk in order is handed to its taker, never collected or held, so a
//! transfer without reordering allocates nothing here. A chunk ahead of its
//! turn waits in the window.
//!
//! Merkle aggregator: BLAKE3(digest_0 || digest_1 || ... || digest_N).
//! Content hash verification compares the aggregated root against the sender's hash.

use rekindle_transport_buff::{Refused, ReorderWindow};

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
    window: ReorderWindow<ChunkEntry>,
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
    /// reordering within `window` chunks, at least one.
    #[must_use]
    pub fn new(window: usize, from: Progress) -> Self {
        Self {
            window: ReorderWindow::starting_at(window, from.next_chunk),
            first: from.next_chunk,
            delivered_bytes: from.bytes,
            digest_aggregator: from.digests,
        }
    }

    /// How far delivery got.
    #[must_use]
    pub fn progress(&self) -> Progress {
        Progress {
            next_chunk: self.window.next(),
            bytes: self.delivered_bytes,
            digests: self.digest_aggregator.clone(),
        }
    }

    /// Insert a chunk with its digest. The chunks now deliverable, a
    /// contiguous run in index order, are each given to `deliver`.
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
        let Self { window, delivered_bytes, digest_aggregator, .. } = self;
        let taken = window.accept(u64::from(chunk_index), ChunkEntry { data, digest }, |seq, entry| {
            *delivered_bytes += entry.data.len() as u64;
            digest_aggregator.update(&entry.digest);
            deliver(index_of(seq), entry.data);
        });
        match taken {
            Ok(_) => Ok(()),
            // The sender repeated a chunk. The transfer is intact.
            Err(Refused::Delivered | Refused::Held) => Err(ChunkRefused::Duplicate { chunk_index }),
            Err(Refused::Beyond { end }) => Err(ChunkRefused::OutsideWindow { chunk_index, high: end }),
        }
    }

    /// The next chunk index to deliver: every chunk below it is delivered.
    #[must_use]
    pub fn next_expected(&self) -> u64 {
        self.window.next()
    }

    #[must_use]
    pub fn buffered_count(&self) -> usize {
        self.window.len()
    }

    /// The chunks held above [`Self::next_expected`], in index order.
    pub fn held(&self) -> impl DoubleEndedIterator<Item = u32> + '_ {
        self.window.held().map(index_of)
    }

    /// The highest chunk index taken so far (delivered or held); `None`
    /// before any.
    #[must_use]
    pub fn highest_taken(&self) -> Option<u32> {
        let next = self.window.next();
        self.held().next_back().or_else(|| (next > self.first).then(|| index_of(next - 1)))
    }

    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.delivered_bytes
    }

    /// Whether chunks `..total_chunks` are all delivered.
    #[must_use]
    pub fn is_complete(&self, total_chunks: u32) -> bool {
        self.window.next() >= u64::from(total_chunks) && self.window.is_empty()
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
                delivered_chunks = self.window.next(),
                delivered_bytes = self.delivered_bytes,
                buffered = self.window.len(),
                "reassembler: CONTENT HASH MISMATCH"
            );
            Err(ContentHashError::Mismatch { expected: *expected, computed })
        }
    }
}

/// The chunk index a sequence of the window is: only chunk indices are
/// put in it.
fn index_of(seq: u64) -> u32 {
    u32::try_from(seq).expect("the window's sequences are chunk indices")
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
