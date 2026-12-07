//! Inbound operations — application frames, bulk chunks, reassembled payloads.
//!
//! All recv methods take `&self` (not `&mut self`) so the application can
//! send and receive concurrently on the same IpcClient. Internal mutability
//! via tokio::sync::Mutex on the receive channels. The Mutex is uncontended
//! in the common case (one recv task per client) and serializes correctly
//! when multiple tasks recv simultaneously.
//!
//! The bulk channel carries each inbound transfer's chunks in index order,
//! then its one end, completed or failed. Abandoning a transfer
//! ([`InboundReceiver::abandon_inbound`]) goes to the Data lane, which ends it
//! as failed on this channel and tells the sender: there is no local
//! filter to fall out of step with the transfer.
//!
//! A transfer interrupted before its end is suspended, not ended
//! (`stream::resume`): the channel says so after the chunks given of it,
//! and its chunks go on when its sender continues it, on whichever stream
//! that is. Its end still comes once.
//!
//! Reading is what lets a sender send on: each chunk is held against its
//! sender's credit until the application drops it
//! (`stream::flow_control`). A receiver reads the bulk channel either
//! chunk by chunk ([`InboundReceiver::recv_bulk_chunk`]) or whole transfer
//! by whole transfer ([`InboundReceiver::recv_bulk`]), not both: a chunk
//! taken the first way is not in a payload assembled the second.

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use tokio::sync::{mpsc, Mutex};

use super::types::{BulkChunk, BulkError, Inbound};
use crate::v4::io::control_loop::lane::data::{self, ConnectionClosed, DataCommand};
use crate::v4::io::control_loop::BulkDataSignal;

/// Why a transfer whose announced size this process cannot make room for
/// fails.
const NO_ROOM: &str = "no room for the announced size";

/// Why a transfer continued past what this receiver holds of it fails.
const NO_HEAD: &str = "continued from chunks this receiver does not hold";

/// A transfer [`InboundReceiver::recv_bulk`] is assembling.
enum Assembling {
    /// Its payload so far, with room for the whole of what was announced:
    /// made once, at its first chunk, and never grown.
    Payload(Vec<u8>),
    /// The transfer cannot be assembled, for this reason: it is abandoned
    /// and its chunks are let go as they come, until its end.
    Abandoned(&'static str),
}

impl Assembling {
    /// Room for a transfer announced as `announced_bytes`, taken at once.
    fn of(announced_bytes: u64) -> Self {
        let mut payload = Vec::new();
        let room = usize::try_from(announced_bytes).ok().and_then(|bytes| payload.try_reserve_exact(bytes).ok());
        match room {
            Some(()) => Self::Payload(payload),
            None => Self::Abandoned(NO_ROOM),
        }
    }
}

/// What [`InboundReceiver::recv_bulk`] holds of the transfers under way.
/// Kept here, not in a call, so a call that is dropped loses nothing.
#[derive(Default)]
struct Assemblies {
    /// By stream: the transfer open on it and what is assembled of it.
    /// Every transfer under way is here, so that none waits unread behind
    /// another.
    open: HashMap<u8, (uuid::Uuid, Assembling)>,
    /// By transfer: what was assembled of each one suspended, kept for
    /// its chunks to go on.
    suspended: HashMap<uuid::Uuid, Assembling>,
}

impl Assemblies {
    /// The assembly of the transfer `chunk` is of, which is open on the
    /// chunk's stream from here: the one already there, the one kept
    /// since the transfer was suspended, or a new one. A transfer that
    /// goes on past its first chunk with nothing kept of it here cannot
    /// be assembled.
    fn of(&mut self, chunk: &BulkChunk, announced_bytes: u64) -> (&mut Assembling, bool) {
        match self.open.entry(chunk.stream_id) {
            Entry::Occupied(open) => (&mut open.into_mut().1, false),
            Entry::Vacant(stream) => {
                let assembling = match self.suspended.remove(&chunk.transfer_id) {
                    Some(kept) => kept,
                    None if chunk.chunk_seq == 0 => Assembling::of(announced_bytes),
                    None => Assembling::Abandoned(NO_HEAD),
                };
                (&mut stream.insert((chunk.transfer_id, assembling)).1, true)
            }
        }
    }

    /// The transfer open on `stream_id` is suspended: what is assembled of
    /// it is kept under its id.
    fn suspend(&mut self, stream_id: u8, transfer_id: uuid::Uuid) {
        if let Some(assembling) = self.ended(stream_id, transfer_id) {
            self.suspended.insert(transfer_id, assembling);
        }
    }

    /// What was assembled of `transfer_id`, which has ended: open on
    /// `stream_id`, or suspended. `None` when nothing was (a transfer with
    /// no chunk).
    fn ended(&mut self, stream_id: u8, transfer_id: uuid::Uuid) -> Option<Assembling> {
        match self.open.entry(stream_id) {
            // A stream number is reused: only the transfer that ended
            // gives up its assembly.
            Entry::Occupied(open) if open.get().0 == transfer_id => Some(open.remove().1),
            Entry::Occupied(_) | Entry::Vacant(_) => self.suspended.remove(&transfer_id),
        }
    }
}

/// The application's end of the bulk channel.
struct Bulk {
    signals: mpsc::UnboundedReceiver<BulkDataSignal>,
    assemblies: Assemblies,
}

impl Bulk {
    /// The next step of any inbound transfer; `None` on disconnect.
    /// Cancel-safe.
    async fn next(&mut self) -> Option<BulkChunk> {
        self.signals.recv().await.map(BulkChunk::from_signal)
    }
}

/// Inbound receiver state. All methods take `&self` for concurrent send+recv.
pub struct InboundReceiver {
    inbound_rx: Mutex<mpsc::Receiver<Inbound>>,
    bulk: Mutex<Bulk>,
    data_command_tx: mpsc::Sender<DataCommand>,
}

impl InboundReceiver {
    pub(crate) fn new(
        inbound_rx: mpsc::Receiver<Inbound>,
        bulk_signals: mpsc::UnboundedReceiver<BulkDataSignal>,
        data_command_tx: mpsc::Sender<DataCommand>,
    ) -> Self {
        Self {
            inbound_rx: Mutex::new(inbound_rx),
            bulk: Mutex::new(Bulk { signals: bulk_signals, assemblies: Assemblies::default() }),
            data_command_tx,
        }
    }

    /// The next delivery for the application. None on disconnect.
    pub async fn recv(&self) -> Option<Inbound> {
        self.inbound_rx.lock().await.recv().await
    }

    /// The next step of any inbound transfer (streaming API): chunks in
    /// index order per transfer, a suspension when it is interrupted, then
    /// the transfer's end. `None` on disconnect.
    pub async fn recv_bulk_chunk(&self) -> Option<BulkChunk> {
        self.bulk.lock().await.next().await
    }

    /// The next inbound transfer to end: its stream and its whole
    /// payload, or why it failed. `None` on disconnect.
    ///
    /// Every transfer under way is assembled as its chunks arrive, each
    /// chunk copied into its transfer's payload and let go at once, so
    /// the senders of all of them are granted credit as this reads, and
    /// the transfers are returned in the order they end. Cancel-safe: the
    /// payloads being assembled outlive the call.
    ///
    /// A transfer's payload is given room for the whole of what its sender
    /// announced when its first chunk arrives, and is never grown after.
    /// One announced as more than this process can make room for is
    /// abandoned then, its sender told, and returned as failed: at its
    /// first chunk, not when memory runs out under its last.
    ///
    /// A transfer suspended is not returned: what is assembled of it is
    /// kept, and taken up again when its sender continues it, on whichever
    /// stream. It is returned when it ends: whole, or failed when nobody
    /// continued it in time. What is kept ends with this receiver: a
    /// transfer continued on a later connection is one this receiver holds
    /// nothing of.
    pub async fn recv_bulk(&self) -> Option<(u8, Result<Vec<u8>, BulkError>)> {
        let mut bulk = self.bulk.lock().await;
        loop {
            let chunk = bulk.next().await?;
            let (stream_id, transfer_id) = (chunk.stream_id, chunk.transfer_id);
            if chunk.suspended().is_some() {
                bulk.assemblies.suspend(stream_id, transfer_id);
                continue;
            }
            if let Some(reason) = chunk.failure() {
                let reason = match bulk.assemblies.ended(stream_id, transfer_id) {
                    Some(Assembling::Abandoned(why)) => why,
                    Some(Assembling::Payload(_)) | None => reason,
                };
                return Some((stream_id, Err(BulkError::TransferFailed { stream_id, reason })));
            }
            let Some(announced_bytes) = chunk.announced_bytes() else {
                // The transfer completed. One with no chunk has no assembly.
                let ended = match bulk.assemblies.ended(stream_id, transfer_id) {
                    Some(Assembling::Payload(payload)) => Ok(payload),
                    None => Ok(Vec::new()),
                    // It completed before its abandonment reached the lane.
                    Some(Assembling::Abandoned(reason)) => Err(BulkError::TransferFailed { stream_id, reason }),
                };
                return Some((stream_id, ended));
            };
            match bulk.assemblies.of(&chunk, announced_bytes) {
                (Assembling::Payload(payload), _) => payload.extend_from_slice(chunk.payload()),
                // Abandoned already: its chunks are let go until its end.
                (Assembling::Abandoned(_), false) => {}
                (Assembling::Abandoned(reason), true) => {
                    tracing::warn!(stream_id, %transfer_id, announced_bytes, reason, "inbound transfer: not assembled; abandoned");
                    drop(chunk);
                    // With the lanes gone the channel ends, and this
                    // returns `None` at its next step.
                    if self.abandon_inbound(stream_id).await.is_err() {
                        tracing::debug!(stream_id, "inbound transfer: the connection ended before it was abandoned");
                    }
                }
            }
        }
    }

    /// Abandon the peer's inbound transfer on `stream_id`
    /// (`lane::data::abandon_inbound`); its end comes on the bulk channel.
    ///
    /// # Errors
    ///
    /// `ConnectionClosed` when the connection's lanes have ended.
    pub async fn abandon_inbound(&self, stream_id: u8) -> Result<(), ConnectionClosed> {
        data::abandon_inbound(&self.data_command_tx, stream_id).await
    }

    /// Forget the peer's suspended transfer `transfer_id`
    /// (`lane::data::forget_suspended`): it is kept no longer for its
    /// sender to continue, and its end comes on the bulk channel.
    ///
    /// # Errors
    ///
    /// `ConnectionClosed` when the connection's lanes have ended.
    pub async fn forget_suspended(&self, transfer_id: uuid::Uuid) -> Result<(), ConnectionClosed> {
        data::forget_suspended(&self.data_command_tx, transfer_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_made_for_the_whole_of_what_was_announced_or_not_at_all() {
        match Assembling::of(4096) {
            Assembling::Payload(payload) => assert!(payload.is_empty() && payload.capacity() >= 4096),
            Assembling::Abandoned(_) => panic!("4096 bytes have room"),
        }
        assert!(matches!(Assembling::of(0), Assembling::Payload(_)), "nothing announced needs no room");
        assert!(matches!(Assembling::of(u64::MAX), Assembling::Abandoned(NO_ROOM)), "more than an address space holds");
    }

    #[test]
    fn what_is_assembled_of_a_suspended_transfer_is_kept_under_its_id_until_it_ends() {
        let [first, later] = [1, 2].map(uuid::Uuid::from_u128);
        let mut assemblies = Assemblies::default();
        assemblies.open.insert(4, (first, Assembling::Payload(vec![1, 2, 3])));

        // Another transfer than the one open on the stream is not it.
        assemblies.suspend(4, later);
        assert!(assemblies.open.contains_key(&4) && assemblies.suspended.is_empty());

        assemblies.suspend(4, first);
        assert!(assemblies.open.is_empty());
        // The stream carries another transfer meanwhile; the suspended
        // one's end takes its own assembly and leaves that one's.
        assemblies.open.insert(4, (later, Assembling::Payload(vec![9])));
        assert!(matches!(assemblies.ended(4, first), Some(Assembling::Payload(kept)) if kept == [1, 2, 3]));
        assert!(matches!(assemblies.ended(4, later), Some(Assembling::Payload(kept)) if kept == [9]));
        assert!(assemblies.ended(4, later).is_none(), "an end is taken once");
    }
}
