//! Inbound transfers: per stream, the reassembly of a transfer's chunks
//! against what its sender announced of it.
//!
//! A transfer opens with STREAM_OPEN (from chunk 0) or an accepted
//! STREAM_RESUME (from its resume point). Bulk chunks are decrypted on the
//! rayon pool and can overtake the OPEN that precedes them on the wire, so
//! chunks of a stream not yet open are held (at most
//! `EARLY_CHUNKS_PER_STREAM`) and inserted when it opens.
//!
//! The OPEN states the transfer once ([`Announced`]): its bytes, its chunk
//! size and its content hash. Everything else follows from that statement
//! and nothing restates it. The chunk count is derived, never stated
//! beside the size. Chunk `i` is exactly the chunk size, the last the
//! remainder: a chunk of any other length, or at or beyond the end, is
//! refused as it arrives. The transfer is complete when its last chunk is
//! in, whichever arrives last: [`InboundTransfers::settle`] then verifies
//! the content hash and ends it. There is no end frame. A resumed transfer
//! is held to what its first OPEN announced.
//!
//! Each transfer is fenced by the session_seq of the OPEN (or RESUME) that
//! opened it: the peer's session_seq orders everything it sends, so a
//! chunk sent before that OPEN belongs to an earlier transfer on the
//! stream (one that was refused, cancelled or abandoned while its chunks
//! were in flight) and is dropped (`ChunkRefused::Stale`), held early
//! chunks included.
//!
//! A chunk taken is kept until the transfer ends: delivered, or the whole
//! transfer failed and the sender told. The session's stream is reliable
//! and ordered, so the sender is told of a transfer's progress only by
//! the credit it is granted and of its end by STREAM_ACK or STREAM_NACK:
//! nothing of it is ever sent again, and nothing is acknowledged chunk by
//! chunk.
//!
//! Credit (`stream::flow_control`): every chunk that arrives is counted
//! against the session's limit, and every chunk a transfer is given
//! against the transfer's, before any other verdict; a chunk beyond
//! either was sent without credit. A chunk a transfer takes is held
//! ([`Held`]) until whoever has it lets go: the application, or the
//! transfer when it ends holding it. A chunk held for a stream not yet
//! open is a copy outside the receive buffers and is released to the
//! session at once: it is bounded by `EARLY_CHUNKS_PER_STREAM`, and must
//! not keep credit until an OPEN that may never come.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::v4::bulk::pool::PlaintextBuf;
use crate::v4::stream::flow_control::{EndHeld, Held, HeldBuf, ReceiveWindow, Released, Windows};
use crate::v4::wire::constants::INITIAL_SESSION_CREDIT_CHUNKS;
use crate::v4::stream::reassembler::{ChunkRefused, Progress, Reassembler};

/// The most chunks held for a stream not yet open. A chunk overtakes its
/// OPEN only by the workers' reordering, a few packets at most; each held
/// chunk is a copy of up to a whole chunk, so the bound is small.
pub const EARLY_CHUNKS_PER_STREAM: usize = 16;

/// How many chunks of `chunk_size` bytes hold `total_bytes`: every chunk
/// full but the last. `None` when no transfer is so made: bytes with a
/// chunk size of zero, or more chunks than a chunk index names.
#[must_use]
pub fn chunk_count(total_bytes: u64, chunk_size: u32) -> Option<u32> {
    if total_bytes == 0 {
        return Some(0);
    }
    if chunk_size == 0 {
        return None;
    }
    u32::try_from(total_bytes.div_ceil(u64::from(chunk_size))).ok()
}

/// What a STREAM_OPEN states of its transfer, once, before any chunk of
/// it: the transfer's bytes, the size of its chunks, and the Merkle root
/// over their digests. The transfer is held to it from its first chunk to
/// its end, across a resume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Announced {
    total_bytes: u64,
    chunk_size: u32,
    content_hash: [u8; 32],
    /// Derived from the two above.
    chunks: u32,
}

impl Announced {
    /// The statement of a transfer of `total_bytes` in chunks of
    /// `chunk_size`; `None` when no transfer is so made ([`chunk_count`]).
    #[must_use]
    pub fn new(total_bytes: u64, chunk_size: u32, content_hash: [u8; 32]) -> Option<Self> {
        chunk_count(total_bytes, chunk_size).map(|chunks| Self { total_bytes, chunk_size, content_hash, chunks })
    }

    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }

    /// The length of every chunk but the last.
    #[must_use]
    pub fn chunk_size(&self) -> u32 {
        self.chunk_size
    }

    /// Chunks `..chunks()` make up the transfer.
    #[must_use]
    pub fn chunks(&self) -> u32 {
        self.chunks
    }

    #[must_use]
    pub fn content_hash(&self) -> &[u8; 32] {
        &self.content_hash
    }

    /// The exact length of chunk `chunk_index`: the chunk size, or for the
    /// last chunk what remains. `None` at or beyond the transfer's end.
    #[must_use]
    pub fn chunk_len(&self, chunk_index: u32) -> Option<u32> {
        let last = self.chunks.checked_sub(1)?;
        match chunk_index.cmp(&last) {
            std::cmp::Ordering::Less => Some(self.chunk_size),
            std::cmp::Ordering::Equal => {
                let before = u64::from(last) * u64::from(self.chunk_size);
                // At least one byte and at most a chunk, by `chunk_count`.
                Some(u32::try_from(self.total_bytes - before).expect("the last chunk is at most a chunk"))
            }
            std::cmp::Ordering::Greater => None,
        }
    }
}

/// How a transfer ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settlement {
    Completed { transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32 },
    /// The chunks do not prove what was announced.
    Failed { transfer_id: uuid::Uuid, reason: &'static str },
}

/// A transfer ended without completing (CANCEL, RESET, refusal,
/// abandonment, the session's end): what its resume state needs
/// (`stream::resume`).
#[derive(Debug, Clone)]
pub struct Closed {
    pub transfer_id: uuid::Uuid,
    pub progress: Progress,
    /// What its OPEN announced: a resume of it is held to the same.
    pub announced: Announced,
}

/// A grant a receiver owes its sender.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grant {
    /// CHANNEL_CREDIT: the session's limit, with the window every transfer
    /// starts with.
    Session { chunk_limit: u64, stream_window_chunks: u32 },
    /// STREAM_CREDIT: one transfer's limit.
    Transfer { stream_id: u8, transfer_id: uuid::Uuid, chunk_limit: u32 },
}

/// Whether a chunk given to a transfer still counts against the session's
/// window, or was released to it when it was set aside.
#[derive(Clone, Copy)]
enum SessionCredit {
    Held,
    Released,
}

struct Transfer {
    id: uuid::Uuid,
    /// The session_seq of the OPEN or RESUME that opened it.
    opened_at: u64,
    // Declared before `held`: when the transfer ends, the buffers it holds
    // return to their pool before their chunks are released.
    reassembler: Reassembler,
    /// What its OPEN stated of it.
    announced: Announced,
    /// Chunks of it received since it opened: what its sender has spent
    /// of its limit.
    received: u64,
    window: ReceiveWindow,
    /// Chunks of it released, counted by their [`Held`]s.
    released: Arc<AtomicU64>,
    /// One for every chunk the reassembly holds; each leaves with a chunk
    /// delivered.
    held: Vec<Held>,
}

impl Transfer {
    /// Take a chunk sent at `session_seq`, within the transfer's credit
    /// and exactly as its OPEN announced it. The chunks it makes
    /// deliverable are given to `deliver` in index order, each held
    /// against its sender's credit.
    fn insert(
        &mut self,
        chunk_index: u32,
        data: PlaintextBuf,
        digest: [u8; 32],
        session_seq: u64,
        session: &Arc<Released>,
        credit: SessionCredit,
        deliver: &mut dyn FnMut(u32, HeldBuf),
    ) -> Result<(), ChunkRefused> {
        if session_seq < self.opened_at {
            // An earlier transfer's: it spent none of this one's credit.
            if matches!(credit, SessionCredit::Held) {
                session.chunk_dropped();
            }
            return Err(ChunkRefused::Stale { chunk_index });
        }
        // From here the chunk is this transfer's: released when its `Held`
        // drops, on every path.
        let held = match credit {
            SessionCredit::Held => Held::new(session, &self.released),
            SessionCredit::Released => Held::of_transfer_only(session, &self.released),
        };
        self.received += 1;
        if self.received > self.window.granted() {
            return Err(ChunkRefused::BeyondCredit { chunk_index, limit: self.window.granted() });
        }
        let Some(expected) = self.announced.chunk_len(chunk_index) else {
            return Err(ChunkRefused::BeyondEnd { chunk_index, chunks: self.announced.chunks() });
        };
        if u32::try_from(data.len()).ok() != Some(expected) {
            return Err(ChunkRefused::WrongLength { chunk_index, expected });
        }
        // The chunk's hold joins those of the chunks the reassembly keeps
        // before it is offered, so that it is there for whichever chunk
        // the offer delivers; a chunk refused takes its hold back out,
        // which releases it.
        let Self { reassembler, held: holds, .. } = self;
        holds.push(held);
        let taken = reassembler.insert_with_digest(chunk_index, data, digest, |index, data| {
            let held = holds.pop().expect("the reassembly holds a chunk for every one it delivers");
            deliver(index, HeldBuf::new(data, held));
        });
        if taken.is_err() {
            holds.pop();
        }
        taken
    }
}

struct EarlyChunk {
    chunk_index: u32,
    data: PlaintextBuf,
    digest: [u8; 32],
    session_seq: u64,
}

/// Every open inbound transfer, by stream id, and the credit the session's
/// sender is granted.
pub struct InboundTransfers {
    window: usize,
    windows: Windows,
    /// The most transfers open, or ended with the end not yet taken by
    /// the application.
    most: usize,
    open: HashMap<u8, Transfer>,
    early: HashMap<u8, Vec<EarlyChunk>>,
    /// Chunks of the session received: what its sender has spent of the
    /// session's limit.
    received: u64,
    session: ReceiveWindow,
    released: Arc<Released>,
}

impl InboundTransfers {
    /// Transfers reordering chunks within `window` (a power of two),
    /// granting credit under `windows`, at most `most` of them open or
    /// ended and not yet taken by the application.
    #[must_use]
    pub fn new(window: usize, windows: Windows, most: usize) -> Self {
        Self {
            window,
            windows,
            most,
            open: HashMap::new(),
            early: HashMap::new(),
            received: 0,
            session: ReceiveWindow::new(windows.session_chunks, INITIAL_SESSION_CREDIT_CHUNKS),
            released: Released::new(),
        }
    }

    #[must_use]
    pub fn is_open(&self, stream_id: u8) -> bool {
        self.open.contains_key(&stream_id)
    }

    /// Whether as many transfers as allowed are open or ended with their
    /// end not yet taken: another is not opened until the application
    /// takes one's end.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.open.len() + self.released.ends_untaken() >= self.most
    }

    /// The transfer open on `stream_id`, and what it was announced as.
    #[must_use]
    pub fn carried(&self, stream_id: u8) -> Option<(uuid::Uuid, Announced)> {
        self.open.get(&stream_id).map(|transfer| (transfer.id, transfer.announced))
    }

    /// What the application lets go of, for whoever waits to grant on it.
    #[must_use]
    pub fn released(&self) -> &Arc<Released> {
        &self.released
    }

    /// A transfer's end on its way to the application: it counts toward
    /// [`Self::is_full`] until taken.
    #[must_use]
    pub fn end(&self) -> EndHeld {
        self.released.end()
    }

    /// Every grant now due, each given to `grant`: the session's once half
    /// its window is released, and each open transfer's likewise.
    pub fn grants_due(&mut self, mut grant: impl FnMut(Grant)) {
        if let Some(chunk_limit) = self.session.due(self.released.chunks(), self.received) {
            grant(Grant::Session { chunk_limit, stream_window_chunks: self.windows.stream_chunks });
        }
        for (stream_id, transfer) in &mut self.open {
            // A transfer granted every chunk it announced has no use for
            // more.
            if transfer.window.granted() >= u64::from(transfer.announced.chunks()) {
                continue;
            }
            if let Some(limit) = transfer.window.due(transfer.released.load(Ordering::Acquire), transfer.received) {
                grant(Grant::Transfer {
                    stream_id: *stream_id,
                    transfer_id: transfer.id,
                    // A transfer has at most a u32 of chunks.
                    chunk_limit: u32::try_from(limit).unwrap_or(u32::MAX),
                });
            }
        }
    }

    /// Open `transfer_id` on `stream_id`, continuing from `from`
    /// ([`Progress::start`] for STREAM_OPEN, the suspended transfer's
    /// progress for an accepted STREAM_RESUME) by the frame sent at
    /// `opened_at`, held to what its OPEN `announced`. Then insert the
    /// chunks of it that arrived before it (held chunks sent before
    /// `opened_at` are an earlier transfer's and are dropped); the chunks
    /// now deliverable are given to `deliver`, in index order.
    ///
    /// # Errors
    ///
    /// The first early chunk the transfer refuses (the others stay out).
    pub fn open(
        &mut self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        from: Progress,
        announced: Announced,
        opened_at: u64,
        mut deliver: impl FnMut(u32, HeldBuf),
    ) -> Result<(), ChunkRefused> {
        let stream_window = u64::from(self.windows.stream_chunks);
        let transfer = self.open.entry(stream_id).insert_entry(Transfer {
            id: transfer_id,
            opened_at,
            reassembler: Reassembler::new(self.window, from),
            announced,
            received: 0,
            // The session's grant states this window for every transfer:
            // the sender has it from the transfer's start.
            window: ReceiveWindow::new(stream_window, stream_window),
            released: Arc::new(AtomicU64::new(0)),
            held: Vec::new(),
        });
        let transfer = transfer.into_mut();
        for early in self.early.remove(&stream_id).unwrap_or_default() {
            // Released to the session when it was set aside.
            let taken = transfer.insert(
                early.chunk_index,
                early.data,
                early.digest,
                early.session_seq,
                &self.released,
                SessionCredit::Released,
                &mut deliver,
            );
            match taken {
                // An earlier transfer's, or sent twice: neither is a fault
                // of this transfer, and the chunks held after it are still
                // to be taken.
                Ok(()) | Err(ChunkRefused::Stale { .. } | ChunkRefused::Duplicate { .. }) => {}
                Err(refused) => return Err(refused),
            }
        }
        Ok(())
    }

    /// Insert a chunk of `stream_id`; the chunks now deliverable are given
    /// to `deliver`, in index order. A chunk of a stream not yet open is
    /// held until it opens.
    ///
    /// # Errors
    ///
    /// What the reassembler refuses, `Stale` for a chunk sent before the
    /// open transfer's OPEN, `BeyondEnd` for a chunk at or beyond the
    /// announced end, `WrongLength` for one that is not the length its
    /// place has, `EarlyOverflow` when the stream is not open and already
    /// holds `EARLY_CHUNKS_PER_STREAM`, `BeyondCredit` for a chunk beyond
    /// its transfer's limit, or `SessionOverrun` for one beyond the
    /// session's.
    pub fn insert(
        &mut self,
        stream_id: u8,
        chunk_index: u32,
        data: PlaintextBuf,
        digest: [u8; 32],
        session_seq: u64,
        mut deliver: impl FnMut(u32, HeldBuf),
    ) -> Result<(), ChunkRefused> {
        self.received += 1;
        if self.received > self.session.granted() {
            self.released.chunk_dropped();
            return Err(ChunkRefused::SessionOverrun { chunk_index, limit: self.session.granted() });
        }
        if let Some(transfer) = self.open.get_mut(&stream_id) {
            return transfer.insert(chunk_index, data, digest, session_seq, &self.released, SessionCredit::Held, &mut deliver);
        }
        let held = self.early.entry(stream_id).or_default();
        if held.len() >= EARLY_CHUNKS_PER_STREAM {
            self.released.chunk_dropped();
            return Err(ChunkRefused::EarlyOverflow { chunk_index });
        }
        // Held until the stream's next OPEN, which is behind it on the
        // wire and may never come: it must not keep a receive buffer, or
        // the read task could be left none to read that OPEN's chunks
        // into, nor the session's credit.
        held.push(EarlyChunk { chunk_index, data: data.detached(), digest, session_seq });
        self.released.chunk_dropped();
        Ok(())
    }

    /// End `stream_id`'s transfer once every chunk it announced is
    /// delivered: completed when their digests prove the announced hash,
    /// failed otherwise. `None` while a chunk is still to come. The bytes
    /// need no comparison: every chunk was taken at its exact length.
    pub fn settle(&mut self, stream_id: u8) -> Option<Settlement> {
        let transfer = self.open.get(&stream_id)?;
        let announced = transfer.announced;
        if !transfer.reassembler.is_complete(announced.chunks()) {
            return None;
        }
        let transfer = self.open.remove(&stream_id)?;
        let transfer_id = transfer.id;
        Some(if transfer.reassembler.verify_content_hash(announced.content_hash()).is_err() {
            Settlement::Failed { transfer_id, reason: "content hash verification failed" }
        } else {
            Settlement::Completed { transfer_id, total_bytes: announced.total_bytes(), total_chunks: announced.chunks() }
        })
    }

    /// End `stream_id`'s transfer without completing it, dropping any held
    /// early chunks.
    pub fn close(&mut self, stream_id: u8) -> Option<Closed> {
        self.early.remove(&stream_id);
        let transfer = self.open.remove(&stream_id)?;
        Some(Closed {
            transfer_id: transfer.id,
            progress: transfer.reassembler.progress(),
            announced: transfer.announced,
        })
    }

    /// End every open transfer without completing it, dropping what each
    /// held out of order and every early chunk: the session has ended.
    /// The stream of each and what its resume state needs, for it to be
    /// kept and its application told.
    pub fn close_all(&mut self) -> Vec<(u8, Closed)> {
        self.early.clear();
        self.open
            .drain()
            .map(|(stream_id, transfer)| {
                let closed =
                    Closed { transfer_id: transfer.id, progress: transfer.reassembler.progress(), announced: transfer.announced };
                (stream_id, closed)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRANSFER: uuid::Uuid = uuid::Uuid::from_u128(42);
    /// The session_seq of the tests' OPEN; their chunks follow it.
    const OPENED: u64 = 10;
    /// The bytes of each of the tests' chunks.
    const CHUNK: u32 = 10;

    /// Transfers reordering within `window`, under windows no test of
    /// reassembly reaches, the session's already granted.
    fn reassembling(window: usize) -> InboundTransfers {
        let mut transfers = InboundTransfers::new(window, Windows { session_chunks: 1 << 20, stream_chunks: 1 << 20 }, 256);
        transfers.grants_due(|_| {});
        transfers
    }

    /// The grants due now.
    fn grants(transfers: &mut InboundTransfers) -> Vec<Grant> {
        let mut due = Vec::new();
        transfers.grants_due(|grant| due.push(grant));
        due
    }

    /// The session_seq chunk `index` was sent at, after the OPEN.
    fn sent_at(index: u32) -> u64 {
        OPENED + 1 + u64::from(index)
    }

    fn chunk(index: u32) -> (PlaintextBuf, [u8; 32]) {
        sized(index, CHUNK)
    }

    /// Chunk `index` with `len` bytes.
    fn sized(index: u32, len: u32) -> (PlaintextBuf, [u8; 32]) {
        let data = vec![u8::try_from(index % 256).unwrap(); usize::try_from(len).unwrap()];
        let digest = *blake3::hash(&data).as_bytes();
        (PlaintextBuf::Owned(data.into()), digest)
    }

    /// The chunks a step made deliverable, in index order.
    type Delivered = Vec<(u32, HeldBuf)>;

    /// `InboundTransfers::insert`, what it delivered collected.
    fn take(
        transfers: &mut InboundTransfers,
        stream_id: u8,
        index: u32,
        data: PlaintextBuf,
        digest: [u8; 32],
        session_seq: u64,
    ) -> Result<Delivered, ChunkRefused> {
        let mut delivered = Delivered::new();
        transfers.insert(stream_id, index, data, digest, session_seq, |index, chunk| delivered.push((index, chunk))).map(|()| delivered)
    }

    /// `InboundTransfers::open`, what it delivered collected.
    fn opened(
        transfers: &mut InboundTransfers,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        from: Progress,
        announced: Announced,
        opened_at: u64,
    ) -> Result<Delivered, ChunkRefused> {
        let mut delivered = Delivered::new();
        transfers.open(stream_id, transfer_id, from, announced, opened_at, |index, chunk| delivered.push((index, chunk))).map(|()| delivered)
    }

    fn insert(transfers: &mut InboundTransfers, index: u32) -> Vec<u32> {
        let (data, digest) = chunk(index);
        take(transfers, 1, index, data, digest, sent_at(index)).unwrap().into_iter().map(|(i, _)| i).collect()
    }

    /// The sender's Merkle root over chunks `..n`.
    fn root(n: u32) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        for index in 0..n {
            hasher.update(&chunk(index).1);
        }
        *hasher.finalize().as_bytes()
    }

    /// The statement of a transfer of `chunks` whole chunks.
    fn announced(chunks: u32) -> Announced {
        Announced::new(u64::from(chunks) * u64::from(CHUNK), CHUNK, root(chunks)).unwrap()
    }

    /// A transfer of more chunks than any test sends: it never settles.
    fn long() -> Announced {
        Announced::new(4096 * u64::from(CHUNK), CHUNK, [0; 32]).unwrap()
    }

    #[test]
    fn the_chunk_count_and_every_chunks_length_follow_from_the_size() {
        assert_eq!(chunk_count(0, 0), Some(0), "an empty transfer has no chunk");
        assert_eq!(chunk_count(1, 0), None, "bytes need a chunk size");
        assert_eq!(chunk_count(25, 10), Some(3));
        assert_eq!(chunk_count(30, 10), Some(3));
        assert_eq!(chunk_count(u64::from(u32::MAX), 1), Some(u32::MAX));
        assert_eq!(chunk_count(u64::from(u32::MAX) + 1, 1), None, "more chunks than an index names");

        let stated = Announced::new(25, 10, [0; 32]).unwrap();
        assert_eq!(stated.chunks(), 3);
        assert_eq!([0, 1, 2, 3].map(|index| stated.chunk_len(index)), [Some(10), Some(10), Some(5), None]);
        let whole = Announced::new(30, 10, [0; 32]).unwrap();
        assert_eq!(whole.chunk_len(2), Some(10), "a last chunk may be full");
        assert_eq!(Announced::new(0, 10, [0; 32]).unwrap().chunk_len(0), None);
    }

    #[test]
    fn a_receiver_grants_as_its_application_lets_go() {
        let mut transfers = InboundTransfers::new(8, Windows { session_chunks: 4, stream_chunks: 2 }, 256);
        assert_eq!(grants(&mut transfers), [Grant::Session { chunk_limit: 4, stream_window_chunks: 2 }]);
        opened(&mut transfers, 1,TRANSFER, Progress::start(), long(), OPENED).unwrap();
        assert!(grants(&mut transfers).is_empty(), "a transfer starts with its window");

        let (data, digest) = chunk(0);
        let first = take(&mut transfers, 1,0, data, digest, sent_at(0)).unwrap();
        let (data, digest) = chunk(1);
        let second = take(&mut transfers, 1,1, data, digest, sent_at(1)).unwrap();
        assert!(grants(&mut transfers).is_empty(), "the application holds both chunks");

        drop(first);
        assert_eq!(
            grants(&mut transfers),
            [Grant::Transfer { stream_id: 1, transfer_id: TRANSFER, chunk_limit: 3 }],
            "half the transfer's window released; a quarter of the session's is not yet worth a grant"
        );
        drop(second);
        assert_eq!(
            grants(&mut transfers),
            [
                Grant::Session { chunk_limit: 6, stream_window_chunks: 2 },
                Grant::Transfer { stream_id: 1, transfer_id: TRANSFER, chunk_limit: 4 },
            ]
        );
    }

    #[test]
    fn a_transfer_granted_every_chunk_it_announced_is_granted_no_more() {
        let mut transfers = InboundTransfers::new(8, Windows { session_chunks: 64, stream_chunks: 4 }, 256);
        grants(&mut transfers);
        // Three chunks under a window of four: its first grant covers it.
        opened(&mut transfers, 1,TRANSFER, Progress::start(), announced(3), OPENED).unwrap();
        for index in 0..2 {
            let (data, digest) = chunk(index);
            drop(take(&mut transfers, 1,index, data, digest, sent_at(index)).unwrap());
        }
        assert!(
            grants(&mut transfers).iter().all(|grant| !matches!(grant, Grant::Transfer { .. })),
            "half its window is released, and it has nothing left to be granted"
        );
    }

    #[test]
    fn a_chunk_beyond_its_transfers_credit_is_refused() {
        let mut transfers = InboundTransfers::new(8, Windows { session_chunks: 8, stream_chunks: 2 }, 256);
        grants(&mut transfers);
        opened(&mut transfers, 1,TRANSFER, Progress::start(), long(), OPENED).unwrap();
        let _held: Vec<Delivered> = (0..2)
            .map(|index| {
                let (data, digest) = chunk(index);
                take(&mut transfers, 1,index, data, digest, sent_at(index)).unwrap()
            })
            .collect();
        let (data, digest) = chunk(2);
        assert_eq!(
            take(&mut transfers, 1,2, data, digest, sent_at(2)).err(),
            Some(ChunkRefused::BeyondCredit { chunk_index: 2, limit: 2 })
        );
    }

    #[test]
    fn a_chunk_beyond_the_sessions_credit_is_an_overrun() {
        let mut transfers = InboundTransfers::new(8, Windows { session_chunks: 2, stream_chunks: 1 }, 256);
        // Before its first grant the sender has the initial credit only.
        let (data, digest) = chunk(0);
        take(&mut transfers, 1,0, data, digest, sent_at(0)).unwrap();
        let (data, digest) = chunk(0);
        assert_eq!(
            take(&mut transfers, 2,0, data, digest, sent_at(0)).err(),
            Some(ChunkRefused::SessionOverrun { chunk_index: 0, limit: INITIAL_SESSION_CREDIT_CHUNKS })
        );
    }

    #[test]
    fn what_a_transfer_holds_is_released_when_it_ends() {
        let mut transfers = InboundTransfers::new(8, Windows { session_chunks: 4, stream_chunks: 4 }, 256);
        grants(&mut transfers);
        opened(&mut transfers, 1,TRANSFER, Progress::start(), long(), OPENED).unwrap();
        // Held by the reassembly: chunk 0 is missing.
        for index in [1, 2] {
            let (data, digest) = chunk(index);
            assert!(take(&mut transfers, 1,index, data, digest, sent_at(index)).unwrap().is_empty());
        }
        assert_eq!(transfers.released().chunks(), 0);
        let closed = transfers.close(1).unwrap();
        assert_eq!(closed.announced, long(), "what a resume of it is held to");
        assert_eq!(transfers.released().chunks(), 2);
        assert_eq!(grants(&mut transfers), [Grant::Session { chunk_limit: 6, stream_window_chunks: 4 }]);
    }

    #[test]
    fn a_chunk_set_aside_for_a_stream_not_open_keeps_no_session_credit() {
        let mut transfers = InboundTransfers::new(8, Windows { session_chunks: 4, stream_chunks: 4 }, 256);
        grants(&mut transfers);
        let (data, digest) = chunk(0);
        take(&mut transfers, 1,0, data, digest, sent_at(0)).unwrap();
        assert_eq!(transfers.released().chunks(), 1, "released to the session when set aside");
        let delivered = opened(&mut transfers, 1,TRANSFER, Progress::start(), long(), OPENED).unwrap();
        assert_eq!(delivered.len(), 1);
        drop(delivered);
        assert_eq!(transfers.released().chunks(), 1, "and not a second time when the application lets go");
    }

    #[test]
    fn transfers_whose_ends_are_untaken_count_against_the_most_open() {
        let mut transfers = InboundTransfers::new(8, Windows { session_chunks: 4, stream_chunks: 4 }, 2);
        opened(&mut transfers, 1,TRANSFER, Progress::start(), long(), OPENED).unwrap();
        assert!(!transfers.is_full());
        let end = transfers.end();
        assert!(transfers.is_full(), "one open, one ended and not yet taken");
        drop(end);
        assert!(!transfers.is_full());
    }

    #[test]
    fn chunks_sent_before_the_open_belong_to_an_earlier_transfer() {
        let mut transfers = reassembling(8);
        // Held before any OPEN: one chunk of an earlier transfer (sent
        // before this OPEN), one of this transfer that overtook its OPEN.
        let (stale, stale_digest) = chunk(0);
        take(&mut transfers, 1,0, stale, stale_digest, OPENED - 3).unwrap();
        let (data, digest) = chunk(1);
        take(&mut transfers, 1,1, data, digest, sent_at(1)).unwrap();
        // The earlier transfer's chunk is dropped; chunk 1 waits for 0.
        assert!(opened(&mut transfers, 1,TRANSFER, Progress::start(), long(), OPENED).unwrap().is_empty());
        // A late chunk of the earlier transfer, after the OPEN.
        let (late, late_digest) = chunk(0);
        assert_eq!(take(&mut transfers, 1,0, late, late_digest, OPENED - 1).err(), Some(ChunkRefused::Stale { chunk_index: 0 }));
        assert_eq!(insert(&mut transfers, 0), [0, 1]);
    }

    #[test]
    fn chunks_that_overtake_the_open_are_held_then_delivered() {
        let mut transfers = reassembling(8);
        assert_eq!(insert(&mut transfers, 0), [0u32; 0]);
        let delivered: Vec<u32> = opened(&mut transfers, 1,TRANSFER, Progress::start(), long(), OPENED).unwrap().into_iter().map(|(i, _)| i).collect();
        assert_eq!(delivered, [0]);
        assert_eq!(insert(&mut transfers, 1), [1]);
    }

    #[test]
    fn a_chunk_held_twice_ahead_of_its_open_costs_the_transfer_nothing() {
        let mut transfers = reassembling(8);
        for index in [0, 0, 1] {
            assert_eq!(insert(&mut transfers, index), [0u32; 0]);
        }
        let delivered: Vec<u32> =
            opened(&mut transfers, 1,TRANSFER, Progress::start(), long(), OPENED).unwrap().into_iter().map(|(i, _)| i).collect();
        assert_eq!(delivered, [0, 1], "the chunk held after the repeated one is taken");
    }

    #[test]
    fn a_transfer_settles_when_its_last_announced_chunk_is_in_whichever_it_is() {
        // In order.
        let mut transfers = reassembling(8);
        opened(&mut transfers, 1,TRANSFER, Progress::start(), announced(2), OPENED).unwrap();
        insert(&mut transfers, 0);
        assert_eq!(transfers.settle(1), None);
        insert(&mut transfers, 1);
        assert_eq!(
            transfers.settle(1),
            Some(Settlement::Completed { transfer_id: TRANSFER, total_bytes: 20, total_chunks: 2 })
        );
        assert!(!transfers.is_open(1));
        // The last chunk first.
        let mut transfers = reassembling(8);
        opened(&mut transfers, 1,TRANSFER, Progress::start(), announced(2), OPENED).unwrap();
        insert(&mut transfers, 1);
        assert_eq!(transfers.settle(1), None);
        insert(&mut transfers, 0);
        assert!(matches!(transfers.settle(1), Some(Settlement::Completed { .. })));
        // No transfer open on the stream.
        assert_eq!(transfers.settle(2), None);
    }

    #[test]
    fn an_empty_transfer_settles_as_it_opens() {
        let mut transfers = reassembling(8);
        let nothing = Announced::new(0, CHUNK, root(0)).unwrap();
        opened(&mut transfers, 1,TRANSFER, Progress::start(), nothing, OPENED).unwrap();
        assert_eq!(
            transfers.settle(1),
            Some(Settlement::Completed { transfer_id: TRANSFER, total_bytes: 0, total_chunks: 0 })
        );
    }

    #[test]
    fn a_transfer_is_held_to_what_its_open_announced() {
        // A chunk at or beyond the announced end is refused as it arrives.
        let mut transfers = reassembling(8);
        opened(&mut transfers, 1,TRANSFER, Progress::start(), announced(2), OPENED).unwrap();
        let (data, digest) = chunk(2);
        assert_eq!(take(&mut transfers, 1,2, data, digest, sent_at(2)).err(), Some(ChunkRefused::BeyondEnd { chunk_index: 2, chunks: 2 }));

        // Every chunk is exactly the chunk size: one byte more or less,
        // or nothing, is refused.
        for len in [CHUNK + 1, CHUNK - 1, 0] {
            let mut transfers = reassembling(8);
            opened(&mut transfers, 1,TRANSFER, Progress::start(), announced(2), OPENED).unwrap();
            let (data, digest) = sized(0, len);
            assert_eq!(
                take(&mut transfers, 1,0, data, digest, sent_at(0)).err(),
                Some(ChunkRefused::WrongLength { chunk_index: 0, expected: CHUNK }),
                "a chunk of {len} bytes"
            );
        }

        // The last chunk is exactly the remainder.
        let stated = Announced::new(25, CHUNK, [0; 32]).unwrap();
        let mut transfers = reassembling(8);
        opened(&mut transfers, 1,TRANSFER, Progress::start(), stated, OPENED).unwrap();
        let (data, digest) = chunk(2);
        assert_eq!(
            take(&mut transfers, 1,2, data, digest, sent_at(2)).err(),
            Some(ChunkRefused::WrongLength { chunk_index: 2, expected: 5 })
        );
        let mut transfers = reassembling(8);
        opened(&mut transfers, 1,TRANSFER, Progress::start(), stated, OPENED).unwrap();
        let (data, digest) = sized(2, 5);
        assert!(take(&mut transfers, 1,2, data, digest, sent_at(2)).is_ok());
    }

    #[test]
    fn a_transfer_whose_chunks_do_not_prove_the_announced_hash_fails() {
        let mut transfers = reassembling(8);
        let stated = Announced::new(u64::from(CHUNK), CHUNK, [7; 32]).unwrap();
        opened(&mut transfers, 1,TRANSFER, Progress::start(), stated, OPENED).unwrap();
        insert(&mut transfers, 0);
        assert!(matches!(transfers.settle(1), Some(Settlement::Failed { reason: "content hash verification failed", .. })));
    }

    #[test]
    fn early_chunks_are_bounded_and_dropped_with_their_stream() {
        let mut transfers = reassembling(128);
        for index in 0..u32::try_from(EARLY_CHUNKS_PER_STREAM).unwrap() {
            insert(&mut transfers, index);
        }
        let (data, digest) = chunk(99);
        assert_eq!(take(&mut transfers, 1,99, data, digest, sent_at(99)).err(), Some(ChunkRefused::EarlyOverflow { chunk_index: 99 }));
        assert!(transfers.close(1).is_none());
        assert!(transfers.early.is_empty());
    }
}
