//! Inbound transfers: per stream, the reassembly of a transfer's chunks,
//! what its completion must prove, and how far it has been acknowledged.
//!
//! A transfer opens with STREAM_OPEN (from chunk 0) or an accepted
//! STREAM_RESUME (from its resume point). Bulk chunks are decrypted on the
//! rayon pool and can overtake the OPEN that precedes them on the wire, so
//! chunks of a stream not yet open are held (at most
//! `EARLY_CHUNKS_PER_STREAM`) and inserted when it opens.
//!
//! A transfer completes when an [`Expectation`] is set — at OPEN for a
//! transfer of at most one chunk, at STREAM_FIN otherwise — and every
//! expected chunk is delivered: [`InboundTransfers::settle`] then verifies
//! the content hash and the byte count and ends the transfer, whichever
//! chunk or frame arrives last. That is the one completion path, for
//! inline and bulk chunks alike.
//!
//! The expectation fixes the transfer's end (its final size): a chunk at
//! or beyond it is refused, and so is an expectation that conflicts with a
//! chunk already taken or with an earlier one.
//!
//! Each transfer is fenced by the session_seq of the OPEN (or RESUME) that
//! opened it: the peer's session_seq orders everything it sends, so a
//! chunk sent before that OPEN belongs to an earlier transfer on the
//! stream (one that was refused, cancelled or abandoned while its chunks
//! were in flight) and is dropped (`ChunkRefused::Stale`), held early
//! chunks included.
//!
//! No renege: a chunk taken is kept until the transfer ends (delivered,
//! or the whole transfer failed and the sender told). A selective
//! acknowledgement therefore never has to be withdrawn, and the sender
//! releases the packets of every chunk it names, gap blocks included
//! (`handlers::stream::sack`).

use std::collections::HashMap;

use crate::v4::io::lane_channels::PlaintextBuf;
use crate::v4::stream::reassembler::{ChunkRefused, Progress, Reassembler};
use crate::v4::stream::sack::SackBuilder;

/// The most chunks held for a stream not yet open. A chunk overtakes its
/// OPEN only by the workers' reordering, a few packets at most; each held
/// chunk is a copy of up to a whole chunk, so the bound is small.
pub const EARLY_CHUNKS_PER_STREAM: usize = 16;

/// What a transfer's completion must prove.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expectation {
    /// Chunks `..chunks` make up the transfer.
    pub chunks: u32,
    pub total_bytes: u64,
    /// The sender's Merkle root over the chunk digests; all zero when the
    /// sender did not know it (streaming generation).
    pub content_hash: [u8; 32],
}

/// How a transfer ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settlement {
    Completed { transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32 },
    /// The chunks do not prove the expectation.
    Failed { transfer_id: uuid::Uuid, reason: &'static str },
}

/// A selective acknowledgement due for a transfer: every chunk through
/// `cumulative_through` is delivered, and `bitmap` marks the chunks held
/// above it (`stream::sack`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sack {
    pub transfer_id: uuid::Uuid,
    pub cumulative_through: u32,
    pub bitmap: Vec<u8>,
}

/// A transfer ended without completing (CANCEL, RESET, refusal,
/// abandonment): what its resume state needs.
#[derive(Debug, Clone)]
pub struct Closed {
    pub transfer_id: uuid::Uuid,
    pub progress: Progress,
}

struct Transfer {
    transfer_id: uuid::Uuid,
    /// The session_seq of the OPEN or RESUME that opened it.
    opened_at: u64,
    reassembler: Reassembler,
    expected: Option<Expectation>,
    /// Chunks taken since the last STREAM_SACK.
    unacknowledged: u32,
}

impl Transfer {
    /// Take a chunk sent at `session_seq`, within the stated end if one is
    /// stated.
    fn insert(
        &mut self,
        chunk_index: u32,
        data: PlaintextBuf,
        digest: [u8; 32],
        session_seq: u64,
    ) -> Result<Vec<(u32, PlaintextBuf)>, ChunkRefused> {
        if session_seq < self.opened_at {
            return Err(ChunkRefused::Stale { chunk_index });
        }
        if let Some(expected) = self.expected.filter(|expected| chunk_index >= expected.chunks) {
            return Err(ChunkRefused::BeyondEnd { chunk_index, chunks: expected.chunks });
        }
        let delivered = self.reassembler.insert_with_digest(chunk_index, data, digest)?;
        self.unacknowledged = self.unacknowledged.saturating_add(1);
        Ok(delivered)
    }

    /// Fix the transfer's end, stated by a frame sent at `session_seq`:
    /// `Stale` when that frame precedes the transfer's OPEN; refused when it
    /// disagrees with an earlier statement or with a chunk already taken.
    fn expect(&mut self, expected: Expectation, session_seq: u64) -> Result<(), ChunkRefused> {
        if session_seq < self.opened_at {
            return Err(ChunkRefused::Stale { chunk_index: expected.chunks });
        }
        if let Some(stated) = self.expected.filter(|stated| *stated != expected) {
            return Err(ChunkRefused::EndChanged { stated: stated.chunks, now: expected.chunks });
        }
        if let Some(highest) = self.reassembler.highest_taken().filter(|highest| *highest >= expected.chunks) {
            return Err(ChunkRefused::BeyondEnd { chunk_index: highest, chunks: expected.chunks });
        }
        self.expected = Some(expected);
        Ok(())
    }
}

struct EarlyChunk {
    chunk_index: u32,
    data: PlaintextBuf,
    digest: [u8; 32],
    session_seq: u64,
}

/// Every open inbound transfer, by stream id.
pub struct InboundTransfers {
    window: usize,
    open: HashMap<u8, Transfer>,
    early: HashMap<u8, Vec<EarlyChunk>>,
}

impl InboundTransfers {
    /// Transfers reordering chunks within `window` (a power of two).
    #[must_use]
    pub fn new(window: usize) -> Self {
        Self { window, open: HashMap::new(), early: HashMap::new() }
    }

    #[must_use]
    pub fn is_open(&self, stream_id: u8) -> bool {
        self.open.contains_key(&stream_id)
    }

    /// Open `transfer_id` on `stream_id`, continuing from `from`
    /// ([`Progress::start`] for STREAM_OPEN, the suspended transfer's
    /// progress for an accepted STREAM_RESUME) by the frame sent at
    /// `opened_at`, then insert the chunks of it that arrived before it
    /// (held chunks sent before `opened_at` are an earlier transfer's and
    /// are dropped); the chunks now deliverable.
    ///
    /// # Errors
    ///
    /// The first early chunk the transfer refuses (the others stay out).
    pub fn open(
        &mut self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        from: Progress,
        expected: Option<Expectation>,
        opened_at: u64,
    ) -> Result<Vec<(u32, PlaintextBuf)>, ChunkRefused> {
        let transfer = Transfer {
            transfer_id,
            opened_at,
            reassembler: Reassembler::new(self.window, from),
            expected,
            unacknowledged: 0,
        };
        self.open.insert(stream_id, transfer);
        let mut delivered = Vec::new();
        for early in self.early.remove(&stream_id).unwrap_or_default() {
            match self.insert(stream_id, early.chunk_index, early.data, early.digest, early.session_seq) {
                Ok(now) => delivered.extend(now),
                Err(ChunkRefused::Stale { .. }) => {}
                Err(refused) => return Err(refused),
            }
        }
        Ok(delivered)
    }

    /// Insert a chunk of `stream_id`; the chunks now deliverable. A chunk of
    /// a stream not yet open is held until it opens.
    ///
    /// # Errors
    ///
    /// What the reassembler refuses, `Stale` for a chunk sent before the
    /// open transfer's OPEN, `BeyondEnd` for a chunk at or beyond the stated
    /// end, or `EarlyOverflow` when the stream is not open and already holds
    /// `EARLY_CHUNKS_PER_STREAM`.
    pub fn insert(
        &mut self,
        stream_id: u8,
        chunk_index: u32,
        data: PlaintextBuf,
        digest: [u8; 32],
        session_seq: u64,
    ) -> Result<Vec<(u32, PlaintextBuf)>, ChunkRefused> {
        if let Some(transfer) = self.open.get_mut(&stream_id) {
            return transfer.insert(chunk_index, data, digest, session_seq);
        }
        let held = self.early.entry(stream_id).or_default();
        if held.len() >= EARLY_CHUNKS_PER_STREAM {
            return Err(ChunkRefused::EarlyOverflow { chunk_index });
        }
        // Held until the stream's next OPEN, which is behind it on the
        // wire and may never come: it must not keep a receive buffer, or
        // the read task could be left none to read that OPEN's chunks into.
        held.push(EarlyChunk { chunk_index, data: data.detached(), digest, session_seq });
        Ok(Vec::new())
    }

    /// Set what `stream_id`'s completion must prove, as stated by a frame
    /// sent at `session_seq`; `Ok(false)` when no transfer is open on it.
    ///
    /// # Errors
    ///
    /// `Stale` when the frame precedes the open transfer's OPEN;
    /// `EndChanged` when it differs from an earlier expectation;
    /// `BeyondEnd` when a chunk already taken lies at or beyond its end.
    pub fn expect(&mut self, stream_id: u8, expected: Expectation, session_seq: u64) -> Result<bool, ChunkRefused> {
        match self.open.get_mut(&stream_id) {
            None => Ok(false),
            Some(transfer) => transfer.expect(expected, session_seq).map(|()| true),
        }
    }

    /// End `stream_id`'s transfer once its expectation is set and every
    /// expected chunk is delivered: completed when the chunks prove it,
    /// failed otherwise. `None` while it is still waiting.
    pub fn settle(&mut self, stream_id: u8) -> Option<Settlement> {
        let transfer = self.open.get(&stream_id)?;
        let expected = transfer.expected?;
        if !transfer.reassembler.is_complete(expected.chunks) {
            return None;
        }
        let transfer = self.open.remove(&stream_id)?;
        let transfer_id = transfer.transfer_id;
        let reassembler = &transfer.reassembler;
        Some(if reassembler.verify_content_hash(&expected.content_hash).is_err() {
            Settlement::Failed { transfer_id, reason: "content hash verification failed" }
        } else if reassembler.total_bytes() != expected.total_bytes {
            Settlement::Failed { transfer_id, reason: "byte count differs from the sender's" }
        } else {
            Settlement::Completed { transfer_id, total_bytes: expected.total_bytes, total_chunks: expected.chunks }
        })
    }

    /// End `stream_id`'s transfer without completing it, dropping any held
    /// early chunks.
    pub fn close(&mut self, stream_id: u8) -> Option<Closed> {
        self.early.remove(&stream_id);
        let transfer = self.open.remove(&stream_id)?;
        Some(Closed { transfer_id: transfer.transfer_id, progress: transfer.reassembler.progress() })
    }

    /// A STREAM_SACK for `stream_id` once `stride` more chunks are taken
    /// since the last one: the cumulative point (every chunk through it is
    /// delivered) and a bitmap of the chunks held above it. The sender
    /// releases the packets of every chunk it names. `None` while nothing
    /// is due, or while no chunk at or after the transfer's first is
    /// delivered (a cumulative point below the first chunk cannot be
    /// stated).
    pub fn acknowledgement_due(&mut self, stream_id: u8, stride: u32) -> Option<Sack> {
        let transfer = self.open.get_mut(&stream_id)?;
        if transfer.unacknowledged < stride.max(1) {
            return None;
        }
        let cumulative_through = u32::try_from(transfer.reassembler.next_expected().checked_sub(1)?).ok()?;
        let mut builder = SackBuilder::new(cumulative_through);
        for held in transfer.reassembler.held() {
            builder.mark_received(held);
        }
        let (cumulative_through, bitmap) = builder.build();
        transfer.unacknowledged = 0;
        Some(Sack { transfer_id: transfer.transfer_id, cumulative_through, bitmap })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRANSFER: uuid::Uuid = uuid::Uuid::from_u128(42);
    /// The session_seq of the tests' OPEN; their chunks follow it.
    const OPENED: u64 = 10;
    /// The session_seq of the tests' FIN, after their OPEN.
    const FIN_AT: u64 = OPENED + 1_000;

    #[test]
    fn a_fin_sent_before_the_open_ends_nothing() {
        let expected = Expectation { chunks: 1, total_bytes: 10, content_hash: root(1) };
        let mut transfers = InboundTransfers::new(8);
        transfers.open(1, TRANSFER, Progress::start(), None, OPENED).unwrap();
        assert_eq!(transfers.expect(1, expected, OPENED - 1), Err(ChunkRefused::Stale { chunk_index: 1 }));
        insert(&mut transfers, 0);
        assert_eq!(transfers.settle(1), None, "the earlier transfer's FIN set no end");
    }

    /// The session_seq chunk `index` was sent at, after the OPEN.
    fn sent_at(index: u32) -> u64 {
        OPENED + 1 + u64::from(index)
    }

    fn chunk(index: u32) -> (PlaintextBuf, [u8; 32]) {
        let data = vec![u8::try_from(index % 256).unwrap(); 10];
        let digest = *blake3::hash(&data).as_bytes();
        (PlaintextBuf::Owned(data.into()), digest)
    }

    fn insert(transfers: &mut InboundTransfers, index: u32) -> Vec<u32> {
        let (data, digest) = chunk(index);
        transfers.insert(1, index, data, digest, sent_at(index)).unwrap().into_iter().map(|(i, _)| i).collect()
    }

    #[test]
    fn chunks_sent_before_the_open_belong_to_an_earlier_transfer() {
        let mut transfers = InboundTransfers::new(8);
        // Held before any OPEN: one chunk of an earlier transfer (sent
        // before this OPEN), one of this transfer that overtook its OPEN.
        let (stale, stale_digest) = chunk(0);
        transfers.insert(1, 0, stale, stale_digest, OPENED - 3).unwrap();
        let (data, digest) = chunk(1);
        transfers.insert(1, 1, data, digest, sent_at(1)).unwrap();
        // The earlier transfer's chunk is dropped; chunk 1 waits for 0.
        assert!(transfers.open(1, TRANSFER, Progress::start(), None, OPENED).unwrap().is_empty());
        // A late chunk of the earlier transfer, after the OPEN.
        let (late, late_digest) = chunk(0);
        assert_eq!(transfers.insert(1, 0, late, late_digest, OPENED - 1).err(), Some(ChunkRefused::Stale { chunk_index: 0 }));
        assert_eq!(insert(&mut transfers, 0), [0, 1]);
    }

    /// The sender's Merkle root over chunks `..n`.
    fn root(n: u32) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        for index in 0..n {
            hasher.update(&chunk(index).1);
        }
        *hasher.finalize().as_bytes()
    }

    #[test]
    fn chunks_that_overtake_the_open_are_held_then_delivered() {
        let mut transfers = InboundTransfers::new(8);
        assert!(insert(&mut transfers, 0).is_empty());
        let delivered: Vec<u32> = transfers.open(1, TRANSFER, Progress::start(), None, OPENED).unwrap().into_iter().map(|(i, _)| i).collect();
        assert_eq!(delivered, [0]);
        assert_eq!(insert(&mut transfers, 1), [1]);
    }

    #[test]
    fn a_transfer_settles_when_the_last_expected_piece_arrives_whichever_it_is() {
        let expected = Expectation { chunks: 2, total_bytes: 20, content_hash: root(2) };
        // FIN before the chunks.
        let mut transfers = InboundTransfers::new(8);
        transfers.open(1, TRANSFER, Progress::start(), None, OPENED).unwrap();
        assert_eq!(transfers.expect(1, expected, FIN_AT), Ok(true));
        insert(&mut transfers, 1);
        assert_eq!(transfers.settle(1), None);
        insert(&mut transfers, 0);
        assert_eq!(
            transfers.settle(1),
            Some(Settlement::Completed { transfer_id: TRANSFER, total_bytes: 20, total_chunks: 2 })
        );
        assert!(!transfers.is_open(1));
        // The chunks before the FIN.
        let mut transfers = InboundTransfers::new(8);
        transfers.open(1, TRANSFER, Progress::start(), None, OPENED).unwrap();
        insert(&mut transfers, 0);
        insert(&mut transfers, 1);
        assert_eq!(transfers.settle(1), None);
        assert_eq!(transfers.expect(1, expected, FIN_AT), Ok(true));
        assert!(matches!(transfers.settle(1), Some(Settlement::Completed { .. })));
        // No transfer open on the stream.
        assert_eq!(transfers.expect(2, expected, FIN_AT), Ok(false));
    }

    #[test]
    fn the_stated_end_is_fixed() {
        let expected = Expectation { chunks: 2, total_bytes: 20, content_hash: root(2) };
        // A chunk at or beyond the end, after it is stated.
        let mut transfers = InboundTransfers::new(8);
        transfers.open(1, TRANSFER, Progress::start(), None, OPENED).unwrap();
        transfers.expect(1, expected, FIN_AT).unwrap();
        let (data, digest) = chunk(2);
        assert_eq!(transfers.insert(1, 2, data, digest, sent_at(2)).err(), Some(ChunkRefused::BeyondEnd { chunk_index: 2, chunks: 2 }));
        // A second, different statement.
        let other = Expectation { chunks: 3, ..expected };
        assert_eq!(transfers.expect(1, other, FIN_AT), Err(ChunkRefused::EndChanged { stated: 2, now: 3 }));
        assert_eq!(transfers.expect(1, expected, FIN_AT), Ok(true), "the same statement again is no change");
        // A statement below a chunk already taken.
        let mut transfers = InboundTransfers::new(8);
        transfers.open(1, TRANSFER, Progress::start(), None, OPENED).unwrap();
        insert(&mut transfers, 4);
        assert_eq!(transfers.expect(1, expected, FIN_AT), Err(ChunkRefused::BeyondEnd { chunk_index: 4, chunks: 2 }));
    }

    #[test]
    fn a_sack_names_the_chunks_held_above_its_cumulative_point() {
        let mut transfers = InboundTransfers::new(16);
        transfers.open(1, TRANSFER, Progress::start(), None, OPENED).unwrap();
        for index in [0, 1, 4, 6] {
            insert(&mut transfers, index);
        }
        let sack = transfers.acknowledgement_due(1, 4).unwrap();
        assert_eq!(sack.cumulative_through, 1);
        let named: Vec<u32> =
            crate::v4::stream::sack::SackBitmap::new(sack.cumulative_through, &sack.bitmap).acknowledged_chunks().collect();
        assert_eq!(named, [4, 6]);
    }

    #[test]
    fn no_sack_while_no_chunk_is_delivered() {
        let mut transfers = InboundTransfers::new(16);
        transfers.open(1, TRANSFER, Progress::start(), None, OPENED).unwrap();
        for index in 1..5 {
            insert(&mut transfers, index);
        }
        assert_eq!(transfers.acknowledgement_due(1, 4), None, "chunk 0 is missing: no cumulative point to state");
        insert(&mut transfers, 0);
        assert_eq!(transfers.acknowledgement_due(1, 4).map(|sack| sack.cumulative_through), Some(4));
    }

    #[test]
    fn a_transfer_whose_chunks_do_not_prove_it_fails() {
        let mut transfers = InboundTransfers::new(8);
        transfers.open(1, TRANSFER, Progress::start(), Some(Expectation { chunks: 1, total_bytes: 10, content_hash: [7; 32] }), OPENED).unwrap();
        insert(&mut transfers, 0);
        assert!(matches!(transfers.settle(1), Some(Settlement::Failed { reason: "content hash verification failed", .. })));

        let mut transfers = InboundTransfers::new(8);
        transfers.open(1, TRANSFER, Progress::start(), Some(Expectation { chunks: 1, total_bytes: 11, content_hash: root(1) }), OPENED).unwrap();
        insert(&mut transfers, 0);
        assert!(matches!(transfers.settle(1), Some(Settlement::Failed { reason: "byte count differs from the sender's", .. })));
    }

    #[test]
    fn early_chunks_are_bounded_and_dropped_with_their_stream() {
        let mut transfers = InboundTransfers::new(128);
        for index in 0..u32::try_from(EARLY_CHUNKS_PER_STREAM).unwrap() {
            insert(&mut transfers, index);
        }
        let (data, digest) = chunk(99);
        assert_eq!(transfers.insert(1, 99, data, digest, sent_at(99)).err(), Some(ChunkRefused::EarlyOverflow { chunk_index: 99 }));
        assert!(transfers.close(1).is_none());
        assert!(transfers.early.is_empty());
    }

    #[test]
    fn a_sack_is_due_every_stride_of_delivered_chunks() {
        let mut transfers = InboundTransfers::new(16);
        transfers.open(1, TRANSFER, Progress::start(), None, OPENED).unwrap();
        for index in 0..3 {
            insert(&mut transfers, index);
        }
        assert_eq!(transfers.acknowledgement_due(1, 4), None);
        insert(&mut transfers, 3);
        let sack = transfers.acknowledgement_due(1, 4).unwrap();
        assert_eq!((sack.transfer_id, sack.cumulative_through), (TRANSFER, 3));
        assert_eq!(transfers.acknowledgement_due(1, 4), None);
    }
}
