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
//! ([`InboundReceiver::abandon_bulk`]) goes to the Data lane, which ends it
//! as failed on this channel and tells the sender: there is no local
//! filter to fall out of step with the transfer.

use std::collections::VecDeque;

use tokio::sync::{mpsc, Mutex};

use super::types::{BulkChunk, BulkError, ClientError, Inbound};
use crate::v4::io::control_loop::lane::data::DataCommand;

/// Inbound receiver state. All methods take `&self` for concurrent send+recv.
pub struct InboundReceiver {
    inbound_rx: Mutex<mpsc::Receiver<Inbound>>,
    bulk_chunk_rx: Mutex<mpsc::Receiver<BulkChunk>>,
    /// Steps of other streams' transfers read while `recv_bulk` assembled
    /// one stream's, kept in arrival order.
    buffered_chunks: Mutex<VecDeque<BulkChunk>>,
    data_command_tx: mpsc::Sender<DataCommand>,
}

impl InboundReceiver {
    pub(crate) fn new(
        inbound_rx: mpsc::Receiver<Inbound>,
        bulk_chunk_rx: mpsc::Receiver<BulkChunk>,
        data_command_tx: mpsc::Sender<DataCommand>,
    ) -> Self {
        Self {
            inbound_rx: Mutex::new(inbound_rx),
            bulk_chunk_rx: Mutex::new(bulk_chunk_rx),
            buffered_chunks: Mutex::new(VecDeque::new()),
            data_command_tx,
        }
    }

    /// The next delivery for the application. None on disconnect.
    pub async fn recv(&self) -> Option<Inbound> {
        self.inbound_rx.lock().await.recv().await
    }

    /// The next step of any inbound transfer (streaming API): chunks in
    /// index order per stream, then the transfer's end. `None` on
    /// disconnect.
    pub async fn recv_bulk_chunk(&self) -> Option<BulkChunk> {
        if let Some(chunk) = self.buffered_chunks.lock().await.pop_front() {
            return Some(chunk);
        }
        self.bulk_chunk_rx.lock().await.recv().await
    }

    /// The next whole inbound transfer: its stream and its payload, or why
    /// it failed. Steps of other streams read meanwhile stay buffered, in
    /// order, for later calls. `None` on disconnect.
    pub async fn recv_bulk(&self) -> Option<(u8, Result<Vec<u8>, BulkError>)> {
        let mut payload = Vec::new();
        let mut stream: Option<u8> = None;
        loop {
            let chunk = self.next_of(stream).await?;
            let stream_id = *stream.get_or_insert(chunk.stream_id);
            if let Some(reason) = chunk.failure() {
                return Some((stream_id, Err(BulkError::TransferFailed { stream_id, reason })));
            }
            if chunk.is_last() {
                return Some((stream_id, Ok(payload)));
            }
            payload.extend_from_slice(chunk.payload());
        }
    }

    /// Abandon the inbound transfer on `stream_id`: it ends as failed on the
    /// bulk channel, and the sender is told (STREAM_NACK,
    /// `ReceiverAbandoned`) so it stops sending.
    ///
    /// # Errors
    ///
    /// `ConnectionClosed` when the connection's lanes have ended.
    pub async fn abandon_bulk(&self, stream_id: u8) -> Result<(), ClientError> {
        self.data_command_tx
            .send(DataCommand::AbandonInbound { stream_id })
            .await
            .map_err(|_| ClientError::ConnectionClosed)
    }

    /// The next step of `stream`'s transfer (any stream's when `None`),
    /// buffered steps first; steps of other streams are buffered.
    async fn next_of(&self, stream: Option<u8>) -> Option<BulkChunk> {
        {
            let mut buffered = self.buffered_chunks.lock().await;
            let position = match stream {
                None => (!buffered.is_empty()).then_some(0),
                Some(stream_id) => buffered.iter().position(|chunk| chunk.stream_id == stream_id),
            };
            if let Some(chunk) = position.and_then(|index| buffered.remove(index)) {
                return Some(chunk);
            }
        }
        let mut rx = self.bulk_chunk_rx.lock().await;
        loop {
            let chunk = rx.recv().await?;
            match stream {
                Some(stream_id) if chunk.stream_id != stream_id => self.buffered_chunks.lock().await.push_back(chunk),
                _ => return Some(chunk),
            }
        }
    }
}
