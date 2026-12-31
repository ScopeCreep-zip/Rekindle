//! Bulk file transfer over Veilid app_message.
//!
//! Chunked transfer with credit-based flow control, in-order reassembly,
//! BLAKE3 verification of each chunk and of the whole content, cancel/resume.
//!
//! The sender waits for the receiver to accept its offer, has at most
//! `DEFAULT_CREDITS` chunks unacknowledged, and has sent the file once the
//! receiver has verified it. A receiver that says nothing for
//! `TRANSFER_TIMEOUT_SECS` ends the transfer.
//!
//! Uses `ReorderWindow` of `rekindle-transport-buff` for out-of-order chunk
//! reassembly.
//!
//! Wire format uses TypeId 0x30 (BulkTransfer) within the existing frame.rs
//! protocol. The payload is a postcard-serialized `TransferFrame`.
//!
//! Chunk size: 16KB default (leaves room for framing within Veilid's 32KB limit).
//! Credits: 8 inflight chunks default.
//! Typical throughput: ~1 MB/s over Veilid private routes.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::watch;
use tracing::{debug, info, warn, trace};

use rekindle_transport_buff::{Refused, ReorderWindow};

/// TypeId byte for bulk transfer frames within the frame.rs protocol.
pub const TYPEID_BULK_TRANSFER: u8 = 0x30;

/// Default chunk size — 16KB leaves room for framing + postcard overhead
/// within Veilid's 32KB app_message limit.
pub const DEFAULT_CHUNK_SIZE: u32 = 16_384;

/// Default inflight credit limit — max chunks sent before waiting for ack.
pub const DEFAULT_CREDITS: u64 = 8;

/// Maximum transfer size — 4GB. Larger files need a different approach
/// (DHT-based content addressing, not app_message streaming).
pub const MAX_TRANSFER_SIZE: u64 = 4 * 1024 * 1024 * 1024;

/// Ack interval — receiver sends ChunkAck every N received chunks.
pub const ACK_INTERVAL: u32 = 4;

/// Transfer timeout — cancel if no progress for this duration.
pub const TRANSFER_TIMEOUT_SECS: u64 = 120;

/// How many chunks, from the next to write, a receiver takes out of order.
const REORDER_WINDOW: usize = 256;

// ── Wire format ────────────────────────────────────────────────────

/// Transfer frame — serialized via postcard, wrapped in frame.rs envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TransferFrame {
    /// Sender → Receiver: "I want to send you this file."
    /// `sender_peer_key` is the sender's identity for reply routing.
    /// Under Veilid safety routing, msg.sender() returns None — the
    /// application layer MUST embed sender identity in the payload.
    Offer {
        transfer_id: [u8; 16],
        sender_peer_key: String,
        filename: String,
        total_size: u64,
        chunk_size: u32,
        chunk_count: u32,
        content_hash: [u8; 32],
        media_type: String,
    },
    /// Receiver → Sender: "Go ahead, starting from this chunk."
    /// `max_size` is the receiver's maximum acceptable transfer size in
    /// bytes. If the sender's offer exceeds this, the sender cancels.
    /// 0 means the receiver accepts any size up to MAX_TRANSFER_SIZE.
    Accept {
        transfer_id: [u8; 16],
        start_chunk: u32,
        max_size: u64,
    },
    /// Receiver → Sender: "I don't want this file."
    Reject {
        transfer_id: [u8; 16],
        reason: String,
    },
    /// Sender → Receiver: one chunk of file data.
    Chunk {
        transfer_id: [u8; 16],
        chunk_index: u32,
        chunk_hash: [u8; 32],
        data: Vec<u8>,
    },
    /// Receiver → Sender: "I've received up to this chunk, send more."
    ChunkAck {
        transfer_id: [u8; 16],
        received_count: u32,
    },
    /// Sender → Receiver: "All chunks sent, verify the content hash."
    Fin {
        transfer_id: [u8; 16],
        final_hash: [u8; 32],
    },
    /// Receiver → Sender: "Content hash verified (or not)."
    Verify {
        transfer_id: [u8; 16],
        hash_match: bool,
    },
    /// Either → Either: "Cancel this transfer."
    Cancel {
        transfer_id: [u8; 16],
        reason: String,
    },
    /// Receiver → Sender: "Resume from this point."
    Resume {
        transfer_id: [u8; 16],
        last_contiguous_chunk: u32,
    },
}

impl TransferFrame {
    pub fn transfer_id(&self) -> &[u8; 16] {
        match self {
            Self::Offer { transfer_id, .. }
            | Self::Accept { transfer_id, .. }
            | Self::Reject { transfer_id, .. }
            | Self::Chunk { transfer_id, .. }
            | Self::ChunkAck { transfer_id, .. }
            | Self::Fin { transfer_id, .. }
            | Self::Verify { transfer_id, .. }
            | Self::Cancel { transfer_id, .. }
            | Self::Resume { transfer_id, .. } => transfer_id,
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, postcard::Error> {
        let payload = postcard::to_allocvec(self)?;
        let mut frame = Vec::with_capacity(1 + payload.len());
        frame.push(TYPEID_BULK_TRANSFER);
        frame.extend_from_slice(&payload);
        Ok(frame)
    }

    pub fn decode(data: &[u8]) -> Result<Self, postcard::Error> {
        if data.is_empty() {
            return Err(postcard::Error::DeserializeUnexpectedEnd);
        }
        // Skip TypeId byte (0x30) — already routed by dispatch
        let payload = if data[0] == TYPEID_BULK_TRANSFER { &data[1..] } else { data };
        postcard::from_bytes(payload)
    }
}

// ── Re-export types from rekindle-types (SSOT) ────────────────────

pub use rekindle_types::transport::{TransferProgress, TransferDirection, TransferStatus};

// ── Sender ─────────────────────────────────────────────────────────

/// Sends a file to a peer in chunks over app_message.
/// Takes raw primitives (RouteResolver, VeilidAPI, Config) — NOT Arc<TransportNode>.
pub struct BulkSender {
    resolver: Arc<crate::resolver::RouteResolver>,
    api: veilid_core::VeilidAPI,
    config: Arc<crate::config::TransportConfig>,
    /// Where the receivers' answers arrive.
    transfers: Arc<TransferRegistry>,
}

impl BulkSender {
    pub(crate) fn new(
        resolver: Arc<crate::resolver::RouteResolver>,
        api: veilid_core::VeilidAPI,
        config: Arc<crate::config::TransportConfig>,
        transfers: Arc<TransferRegistry>,
    ) -> Self {
        Self { resolver, api, config, transfers }
    }

    /// Send a file to a peer. Returns once the peer has verified it, or
    /// with why it has not. `own_key` is this end's key as the peer knows
    /// it: where the peer sends its answers.
    pub async fn send_file(
        &self,
        own_key: &str,
        peer_key: &str,
        file_path: &Path,
        media_type: &str,
    ) -> Result<rekindle_types::transport::TransferProgress, TransferError> {
        // Validate file
        let metadata = tokio::fs::metadata(file_path).await
            .map_err(|e| TransferError::FileError(format!("cannot read {}: {e}", file_path.display())))?;
        let total_size = metadata.len();
        if total_size > MAX_TRANSFER_SIZE {
            return Err(TransferError::FileTooLarge { size: total_size, max: MAX_TRANSFER_SIZE });
        }
        if total_size == 0 {
            return Err(TransferError::FileError("empty file".into()));
        }

        let chunk_size = DEFAULT_CHUNK_SIZE;
        let chunk_count = u32::try_from(total_size.div_ceil(u64::from(chunk_size)))
            .expect("MAX_TRANSFER_SIZE is fewer chunks than a u32 counts");

        // Hash entire file for content verification
        let content_hash = hash_file(file_path).await?;

        let transfer_id = generate_transfer_id();
        let filename = file_path.file_name()
            .map_or_else(|| "unnamed".into(), |n| n.to_string_lossy().to_string());

        // Resolve peer route
        let target = match self.resolver.resolve(peer_key).await {
            crate::resolver::ResolveResult::Found(t) => t,
            crate::resolver::ResolveResult::UnknownPeer => return Err(TransferError::PeerUnreachable("unknown peer".into())),
            crate::resolver::ResolveResult::NoRoute => return Err(TransferError::PeerUnreachable("no route".into())),
            crate::resolver::ResolveResult::CircuitOpen => return Err(TransferError::PeerUnreachable("circuit open".into())),
        };

        let file = tokio::fs::File::open(file_path).await
            .map_err(|e| TransferError::FileError(format!("open: {e}")))?;
        let start = Instant::now();
        let outgoing = Outgoing {
            transfer_id,
            // Under Veilid safety routing msg.sender() is None: the payload
            // is the only place the receiver learns where to answer.
            sender_peer_key: own_key.to_string(),
            filename: filename.clone(),
            total_size,
            chunk_size,
            chunk_count,
            content_hash,
            media_type: media_type.to_string(),
        };
        let target = &target;
        let sent = outgoing
            .send(&self.transfers, file, |frame| async move { self.send_frame(target, &frame).await })
            .await;
        if let Err(e) = sent {
            // The receiver need not wait for the rest. It may be why there
            // is none, or be gone: nothing more is owed to it.
            let cancel = TransferFrame::Cancel { transfer_id, reason: e.to_string() };
            if let Err(unsent) = self.send_frame(target, &cancel).await {
                debug!(error = %unsent, "transfer cancel not sent");
            }
            return Err(e);
        }

        let elapsed = start.elapsed();
        let throughput = if elapsed.as_secs() > 0 { total_size / elapsed.as_secs() } else { total_size };

        info!(
            filename = %filename,
            elapsed_ms = elapsed.as_millis(),
            throughput_kbs = throughput / 1024,
            "bulk transfer complete"
        );

        Ok(rekindle_types::transport::TransferProgress {
            transfer_id,
            filename,
            total_size,
            bytes_transferred: total_size,
            chunks_received: chunk_count,
            chunk_count,
            direction: rekindle_types::transport::TransferDirection::Send,
            status: rekindle_types::transport::TransferStatus::Completed,
            elapsed_secs: elapsed.as_secs(),
            throughput_bytes_per_sec: throughput,
        })
    }

    async fn send_frame(
        &self,
        target: &crate::broadcast::peer_registry::PeerTarget,
        frame: &TransferFrame,
    ) -> Result<(), TransferError> {
        let wire = frame.encode()
            .map_err(|e| TransferError::SerializationError(format!("{e}")))?;
        let sender = crate::broadcast::send::Sender::new(self.api.clone(), Arc::clone(&self.config));
        sender.send_raw(target, &wire).await
            .map_err(|e| TransferError::SendFailed(format!("{e}")))
    }
}

/// What the receiver of an outbound transfer has said of it so far.
#[derive(Debug, Clone, Default)]
struct Answers {
    /// The first chunk it wants and the most bytes it takes (0: any).
    accepted: Option<(u32, u64)>,
    /// How many chunks it has received.
    received: u32,
    /// Whether what it received is what was offered.
    verified: Option<bool>,
    /// Why the transfer is over, when either end gave it up.
    ended: Option<String>,
}

/// An outbound transfer's place in the registry, where its receiver's
/// answers arrive; given up when dropped.
struct Outbound<'a> {
    registry: &'a TransferRegistry,
    transfer_id: [u8; 16],
    answers: watch::Receiver<Answers>,
}

impl Outbound<'_> {
    /// Wait until `ready` finds what it looks for in the answers. An error
    /// when the transfer is ended, or nothing is heard of it for
    /// `TRANSFER_TIMEOUT_SECS`.
    async fn until<T>(&mut self, ready: impl Fn(&Answers) -> Option<T>) -> Result<T, TransferError> {
        loop {
            {
                let answers = self.answers.borrow_and_update();
                if let Some(reason) = &answers.ended {
                    return Err(TransferError::Cancelled(reason.clone()));
                }
                if let Some(found) = ready(&answers) {
                    return Ok(found);
                }
            }
            tokio::time::timeout(Duration::from_secs(TRANSFER_TIMEOUT_SECS), self.answers.changed()).await
                .map_err(|_| TransferError::TimedOut)?
                .map_err(|_| TransferError::Cancelled("no longer tracked".into()))?;
        }
    }
}

impl Drop for Outbound<'_> {
    fn drop(&mut self) {
        self.registry.outbound.write().remove(&self.transfer_id);
    }
}

/// A file on its way to a peer, as its offer states it.
struct Outgoing {
    transfer_id: [u8; 16],
    sender_peer_key: String,
    filename: String,
    total_size: u64,
    chunk_size: u32,
    chunk_count: u32,
    content_hash: [u8; 32],
    media_type: String,
}

impl Outgoing {
    fn offer(&self) -> TransferFrame {
        TransferFrame::Offer {
            transfer_id: self.transfer_id,
            sender_peer_key: self.sender_peer_key.clone(),
            filename: self.filename.clone(),
            total_size: self.total_size,
            chunk_size: self.chunk_size,
            chunk_count: self.chunk_count,
            content_hash: self.content_hash,
            media_type: self.media_type.clone(),
        }
    }

    /// Offer the file and send it through `send`, no further ahead of the
    /// receiver than `DEFAULT_CREDITS` chunks. Done once the receiver has
    /// verified it.
    async fn send<F, Sent>(
        &self,
        registry: &TransferRegistry,
        mut file: tokio::fs::File,
        send: F,
    ) -> Result<(), TransferError>
    where
        F: Fn(TransferFrame) -> Sent,
        Sent: Future<Output = Result<(), TransferError>>,
    {
        let transfer_id = self.transfer_id;
        // Before the offer goes out: its answer may come at once.
        let mut answers = registry.begin_outbound(transfer_id);
        send(self.offer()).await?;
        info!(filename = %self.filename, size = self.total_size, chunks = self.chunk_count, "bulk transfer offer sent");

        let (first, max_size) = answers.until(|answers| answers.accepted).await?;
        if max_size != 0 && self.total_size > max_size {
            return Err(TransferError::FileTooLarge { size: self.total_size, max: max_size });
        }
        if first > self.chunk_count {
            return Err(TransferError::InvalidChunk(format!("asked for chunk {first} of {}", self.chunk_count)));
        }
        let mut offset = u64::from(first) * u64::from(self.chunk_size);
        file.seek(std::io::SeekFrom::Start(offset)).await
            .map_err(|e| TransferError::FileError(format!("seek {offset}: {e}")))?;

        for chunk_index in first..self.chunk_count {
            let sent = u64::from(chunk_index - first);
            answers.until(|answers| (sent < u64::from(answers.received) + DEFAULT_CREDITS).then_some(())).await?;

            // The last chunk is what remains.
            let length = u64::from(self.chunk_size).min(self.total_size - offset);
            let mut data = vec![0u8; usize::try_from(length).expect("a chunk's length is a u32")];
            file.read_exact(&mut data).await
                .map_err(|e| TransferError::FileError(format!("read chunk {chunk_index}: {e}")))?;
            offset += length;
            let chunk_hash = *blake3::hash(&data).as_bytes();
            send(TransferFrame::Chunk { transfer_id, chunk_index, chunk_hash, data }).await?;
        }

        send(TransferFrame::Fin { transfer_id, final_hash: self.content_hash }).await?;
        if answers.until(|answers| answers.verified).await? {
            Ok(())
        } else {
            Err(TransferError::IntegrityError("the receiver could not verify the file".into()))
        }
    }
}

// ── Receiver ───────────────────────────────────────────────────────

/// State for an active inbound transfer.
///
/// A chunk that arrives early waits in a [`ReorderWindow`]; those in order
/// are ready to write. The file is written and its content hashed in
/// chunk-index order whatever the order of arrival.
pub struct InboundTransfer {
    pub transfer_id: [u8; 16],
    pub filename: String,
    pub total_size: u64,
    pub chunk_size: u32,
    pub chunk_count: u32,
    pub content_hash: [u8; 32],
    pub media_type: String,
    pub sender_key: String,
    pub output_path: PathBuf,
    pub chunks_received: u32,
    pub bytes_received: u64,
    /// The hash of the content written so far: at the end, what the
    /// sender's offer announces (`hash_file`).
    content_hasher: blake3::Hasher,
    /// The chunks that wait for one before them.
    window: ReorderWindow<Vec<u8>>,
    /// The chunks in order, by index, that `drain_ordered` has yet to
    /// write.
    ready: Vec<(u64, Vec<u8>)>,
    pub started_at: Instant,
    pub last_activity: Instant,
    /// How many contiguous chunks have been drained (written + hashed).
    chunks_drained: u32,
    pub status: TransferStatus,
}

impl InboundTransfer {
    /// The transfer `offer` announces, to be written under `download_dir`.
    /// `None` for a frame that is no offer, an offer whose filename is more
    /// than a name (the sender chooses it, and it must not choose the
    /// directory), or one whose sender key is not ASCII, as every key is.
    pub fn new(
        offer: &TransferFrame,
        download_dir: &Path,
    ) -> Option<Self> {
        let TransferFrame::Offer {
            transfer_id, ref sender_peer_key, ref filename, total_size,
            chunk_size, chunk_count, content_hash, ref media_type,
        } = offer else { return None };
        if Path::new(filename).file_name() != Some(std::ffi::OsStr::new(filename)) {
            warn!(filename = %filename, "transfer offer refused: not a plain filename");
            return None;
        }
        // Resolution and delivery cut a peer's key by bytes to log it.
        if !sender_peer_key.is_ascii() {
            warn!(sender = %sender_peer_key, "transfer offer refused: the sender's key is not one");
            return None;
        }

        let output_dir = download_dir.join(hex::encode(transfer_id));
        let output_path = output_dir.join(format!("{filename}.partial"));

        Some(Self {
            transfer_id: *transfer_id,
            filename: filename.clone(),
            total_size: *total_size,
            chunk_size: *chunk_size,
            chunk_count: *chunk_count,
            content_hash: *content_hash,
            media_type: media_type.clone(),
            sender_key: sender_peer_key.clone(),
            output_path,
            chunks_received: 0,
            bytes_received: 0,
            content_hasher: blake3::Hasher::new(),
            window: ReorderWindow::new(REORDER_WINDOW),
            ready: Vec::new(),
            started_at: Instant::now(),
            last_activity: Instant::now(),
            chunks_drained: 0,
            status: TransferStatus::Active,
        })
    }

    /// Accept a chunk. Synchronous — no file I/O.
    ///
    /// Verifies the chunk hash and puts the chunk in its place. File
    /// writes happen in `drain_ordered()`.
    ///
    /// Returns `Ok(true)` if new, `Ok(false)` if the chunk was received
    /// before, `Err` on a hash mismatch or a chunk beyond the window.
    pub fn receive_chunk(
        &mut self,
        chunk_index: u32,
        chunk_hash: &[u8; 32],
        data: &[u8],
    ) -> Result<bool, TransferError> {
        if chunk_index >= self.chunk_count {
            return Err(TransferError::InvalidChunk(format!(
                "index {chunk_index} >= count {}", self.chunk_count
            )));
        }

        let computed = *blake3::hash(data).as_bytes();
        if computed != *chunk_hash {
            warn!(
                chunk = chunk_index,
                expected = hex::encode(chunk_hash),
                computed = hex::encode(computed),
                "chunk hash mismatch"
            );
            return Err(TransferError::IntegrityError(format!(
                "chunk {chunk_index} hash mismatch"
            )));
        }

        let Self { window, ready, .. } = self;
        match window.accept(u64::from(chunk_index), data.to_vec(), |index, chunk| ready.push((index, chunk))) {
            Ok(_) => {
                self.chunks_received += 1;
                self.bytes_received += data.len() as u64;
                self.last_activity = Instant::now();
                trace!(
                    chunk = chunk_index,
                    received = self.chunks_received,
                    waiting = self.window.len(),
                    next = self.window.next(),
                    "chunk received"
                );
                Ok(true)
            }
            Err(refused @ (Refused::Delivered | Refused::Held)) => {
                trace!(chunk = chunk_index, %refused, "chunk received before");
                Ok(false)
            }
            Err(refused @ Refused::Beyond { .. }) => {
                warn!(chunk = chunk_index, %refused, "chunk not taken");
                Err(TransferError::InvalidChunk(format!("chunk {chunk_index}: {refused}")))
            }
        }
    }

    /// Write the chunks in order to the file, hashing the content as it
    /// is written.
    ///
    /// Returns the number of chunks written.
    pub async fn drain_ordered(&mut self) -> Result<u32, TransferError> {
        let to_write = std::mem::take(&mut self.ready);
        if to_write.is_empty() {
            return Ok(0);
        }

        if let Some(parent) = self.output_path.parent() {
            tokio::fs::create_dir_all(parent).await
                .map_err(|e| TransferError::FileError(format!("mkdir: {e}")))?;
        }

        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            // The first write is to an empty file, whatever an earlier
            // transfer left under the name; later ones add to it.
            .truncate(self.chunks_drained == 0)
            .write(true)
            .open(&self.output_path)
            .await
            .map_err(|e| TransferError::FileError(format!("open: {e}")))?;

        let mut drained = 0u32;
        for (seq, chunk) in &to_write {
            let offset = *seq * u64::from(self.chunk_size);
            file.seek(std::io::SeekFrom::Start(offset)).await
                .map_err(|e| TransferError::FileError(format!("seek {seq}: {e}")))?;
            file.write_all(chunk).await
                .map_err(|e| TransferError::FileError(format!("write {seq}: {e}")))?;

            self.content_hasher.update(chunk);
            self.chunks_drained += 1;
            drained += 1;
        }

        file.flush().await
            .map_err(|e| TransferError::FileError(format!("flush: {e}")))?;

        trace!(
            drained,
            total_drained = self.chunks_drained,
            next = self.window.next(),
            waiting = self.window.len(),
            "chunks written"
        );

        Ok(drained)
    }

    /// Verify the content written against the hash its offer announced.
    pub async fn verify(&mut self) -> Result<bool, TransferError> {
        // Drain any remaining buffered chunks
        if self.chunks_drained < self.chunk_count {
            self.drain_ordered().await?;
        }

        if self.chunks_drained < self.chunk_count {
            return Err(TransferError::IncompleteTransfer {
                received: self.chunks_received,
                expected: self.chunk_count,
            });
        }

        let computed = *self.content_hasher.finalize().as_bytes();
        if computed == self.content_hash {
            self.finalize_success().await?;
            return Ok(true);
        }

        self.status = TransferStatus::Failed;
        warn!(
            filename = %self.filename,
            computed = hex::encode(computed),
            expected = hex::encode(self.content_hash),
            "HASH MISMATCH — file corrupted or tampered"
        );
        Ok(false)
    }

    /// Put the verified file under its own name: on disk first, so that the
    /// name never stands for content a crash could still lose. The transfer
    /// is complete only once it is there.
    async fn finalize_success(&mut self) -> Result<(), TransferError> {
        let final_path = self.output_path.with_extension("");
        let put_in_place = async {
            tokio::fs::OpenOptions::new().write(true).open(&self.output_path).await?.sync_all().await?;
            tokio::fs::rename(&self.output_path, &final_path).await?;
            // The rename itself is on disk once its directory is. Windows
            // opens no directory as a file, and needs none for this.
            #[cfg(unix)]
            if let Some(directory) = final_path.parent() {
                tokio::fs::File::open(directory).await?.sync_all().await?;
            }
            Ok::<(), std::io::Error>(())
        };
        if let Err(e) = put_in_place.await {
            self.status = TransferStatus::Failed;
            return Err(TransferError::FileError(format!("put {} in place: {e}", final_path.display())));
        }
        self.output_path = final_path;
        self.status = TransferStatus::Completed;
        let elapsed = self.started_at.elapsed();
        let throughput_kbs = if elapsed.as_secs() > 0 {
            self.bytes_received / elapsed.as_secs() / 1024
        } else {
            self.bytes_received / 1024
        };
        info!(
            filename = %self.filename,
            size = self.total_size,
            elapsed_ms = elapsed.as_millis(),
            throughput_kbs,
            chunks = self.chunk_count,
            "bulk transfer verified + complete"
        );
        Ok(())
    }

    pub fn progress(&self) -> rekindle_types::transport::TransferProgress {
        let elapsed = self.started_at.elapsed().as_secs();
        let throughput = self.bytes_received / elapsed.max(1);
        rekindle_types::transport::TransferProgress {
            transfer_id: self.transfer_id,
            filename: self.filename.clone(),
            total_size: self.total_size,
            bytes_transferred: self.bytes_received,
            chunks_received: self.chunks_received,
            chunk_count: self.chunk_count,
            direction: rekindle_types::transport::TransferDirection::Receive,
            status: self.status,
            elapsed_secs: elapsed,
            throughput_bytes_per_sec: throughput,
        }
    }

    /// Check if transfer has timed out (no activity for TRANSFER_TIMEOUT_SECS).
    pub fn is_timed_out(&self) -> bool {
        self.last_activity.elapsed().as_secs() > TRANSFER_TIMEOUT_SECS
    }

    /// Whether every chunk is received.
    fn is_whole(&self) -> bool {
        self.chunks_received == self.chunk_count
    }

    /// Chunks received and not yet written.
    pub fn buffered_count(&self) -> usize {
        self.window.len() + self.ready.len()
    }
}

// ── Transfer registry ──────────────────────────────────────────────

/// Tracks all active inbound and outbound transfers.
pub struct TransferRegistry {
    inbound: RwLock<HashMap<[u8; 16], InboundTransfer>>,
    /// What the receivers of this end's transfers answer, for the senders
    /// that wait on it.
    outbound: RwLock<HashMap<[u8; 16], watch::Sender<Answers>>>,
    download_dir: PathBuf,
}

impl TransferRegistry {
    pub fn new(download_dir: PathBuf) -> Self {
        Self {
            inbound: RwLock::new(HashMap::new()),
            outbound: RwLock::new(HashMap::new()),
            download_dir,
        }
    }

    /// Track an outbound transfer: what its receiver answers from here on
    /// is there for its sender.
    fn begin_outbound(&self, transfer_id: [u8; 16]) -> Outbound<'_> {
        let (answers_tx, answers) = watch::channel(Answers::default());
        self.outbound.write().insert(transfer_id, answers_tx);
        Outbound { registry: self, transfer_id, answers }
    }

    /// Record an answer to an outbound transfer. `false` when there is no
    /// such transfer.
    fn answered(&self, transfer_id: &[u8; 16], record: impl FnOnce(&mut Answers)) -> bool {
        let outbound = self.outbound.read();
        let Some(answers) = outbound.get(transfer_id) else { return false };
        answers.send_modify(record);
        true
    }

    /// Verify a transfer whose every chunk is in, and tell its sender. One
    /// that fails is kept for diagnostics.
    async fn settle(
        &self,
        mut transfer: InboundTransfer,
        reply_fn: &impl Fn(&str, TransferFrame) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>>,
    ) {
        let transfer_id = transfer.transfer_id;
        let hash_match = match transfer.verify().await {
            Ok(hash_match) => hash_match,
            Err(e) => {
                warn!(error = %e, "transfer not completed");
                transfer.status = TransferStatus::Failed;
                false
            }
        };
        reply_fn(&transfer.sender_key, TransferFrame::Verify { transfer_id, hash_match }).await;
        if !hash_match {
            self.inbound.write().insert(transfer_id, transfer);
        }
    }

    /// Handle an inbound transfer frame.
    ///
    /// `reply_fn` sends a TransferFrame back to the transfer's sender via
    /// DeliveryEngine. The sender's peer_key is embedded in the Offer payload
    /// (not from Veilid's msg.sender() which is None under safety routing).
    /// The dispatch extracts the sender_key from the stored InboundTransfer
    /// and calls DeliveryEngine.deliver(sender_key, reply_wire, Ephemeral).
    pub async fn handle_frame(
        &self,
        frame: TransferFrame,
        reply_fn: impl Fn(&str, TransferFrame) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>,
    ) {
        let tid = *frame.transfer_id();

        match frame {
            TransferFrame::Offer { ref sender_peer_key, .. } => {
                let transfer = InboundTransfer::new(&frame, &self.download_dir);
                if let Some(t) = transfer {
                    let total = t.total_size;
                    let filename = t.filename.clone();
                    // The peer's word: cut by characters, not bytes.
                    let sender: String = t.sender_key.chars().take(16).collect();
                    info!(filename = %filename, size = total, sender, "transfer offer received");
                    self.inbound.write().insert(tid, t);
                    reply_fn(sender_peer_key, TransferFrame::Accept { transfer_id: tid, start_chunk: 0, max_size: MAX_TRANSFER_SIZE }).await;
                }
            }
            TransferFrame::Chunk { transfer_id, chunk_index, chunk_hash, data } => {
                // receive_chunk is synchronous (no I/O).
                // We can hold the write lock for the duration.
                let (sk, recv_result) = {
                    let mut transfers = self.inbound.write();
                    let Some(transfer) = transfers.get_mut(&transfer_id) else { return };
                    // A failed one was cancelled; its sender is told once.
                    if !matches!(transfer.status, TransferStatus::Active) { return }
                    let sk = transfer.sender_key.clone();
                    let result = transfer.receive_chunk(chunk_index, &chunk_hash, &data);
                    (sk, result)
                };
                // Lock released. Now handle the result + drain (async).
                let ack_or_cancel = match recv_result {
                    Ok(true) => {
                        // Drain contiguous chunks to file — async, needs remove/re-insert
                        let Some(mut transfer) = self.inbound.write().remove(&transfer_id) else { return };
                        if let Err(e) = transfer.drain_ordered().await {
                            warn!(error = %e, "drain_ordered failed — cancelling");
                            transfer.status = TransferStatus::Failed;
                            self.inbound.write().insert(transfer_id, transfer);
                            Some(TransferFrame::Cancel { transfer_id, reason: format!("{e}") })
                        } else if transfer.is_whole() {
                            self.settle(transfer, &reply_fn).await;
                            None
                        } else {
                            let ack = if transfer.chunks_received % ACK_INTERVAL == 0 {
                                Some(TransferFrame::ChunkAck { transfer_id, received_count: transfer.chunks_received })
                            } else {
                                None
                            };
                            self.inbound.write().insert(transfer_id, transfer);
                            ack
                        }
                    }
                    Ok(false) => None, // duplicate, no action
                    Err(e) => {
                        warn!(error = %e, chunk = chunk_index, "chunk error — cancelling");
                        if let Some(t) = self.inbound.write().get_mut(&transfer_id) {
                            t.status = TransferStatus::Failed;
                        }
                        Some(TransferFrame::Cancel { transfer_id, reason: format!("{e}") })
                    }
                };
                if let Some(reply) = ack_or_cancel {
                    reply_fn(&sk, reply).await;
                }
            }
            TransferFrame::Fin { transfer_id, final_hash: _ } => {
                // The last chunk settles a transfer, and may come after
                // this. What is left to settle here is one of no chunks.
                let empty = {
                    let mut transfers = self.inbound.write();
                    match transfers.get(&transfer_id) {
                        Some(t) if t.is_whole() && matches!(t.status, TransferStatus::Active) => transfers.remove(&transfer_id),
                        _ => None,
                    }
                };
                if let Some(transfer) = empty {
                    self.settle(transfer, &reply_fn).await;
                }
            }
            TransferFrame::Accept { transfer_id, start_chunk, max_size } => {
                if !self.answered(&transfer_id, |answers| answers.accepted = Some((start_chunk, max_size))) {
                    debug!("accept of no transfer of ours");
                }
            }
            TransferFrame::ChunkAck { transfer_id, received_count } => {
                if !self.answered(&transfer_id, |answers| answers.received = answers.received.max(received_count)) {
                    debug!("acknowledgement of no transfer of ours");
                }
            }
            TransferFrame::Verify { transfer_id, hash_match } => {
                if !self.answered(&transfer_id, |answers| answers.verified = Some(hash_match)) {
                    debug!("verification of no transfer of ours");
                }
            }
            TransferFrame::Reject { transfer_id, reason } => {
                if !self.answered(&transfer_id, |answers| answers.ended = Some(reason)) {
                    debug!("rejection of no transfer of ours");
                }
            }
            TransferFrame::Cancel { transfer_id, reason } => {
                if self.answered(&transfer_id, |answers| answers.ended = Some(reason.clone())) {
                    return;
                }
                let removed = { self.inbound.write().remove(&transfer_id) };
                if let Some(mut transfer) = removed {
                    transfer.status = TransferStatus::Cancelled;
                    info!(filename = %transfer.filename, reason = %reason, "transfer cancelled");
                    let _ = tokio::fs::remove_file(&transfer.output_path).await;
                    if let Some(parent) = transfer.output_path.parent() {
                        let _ = tokio::fs::remove_dir(parent).await;
                    }
                }
            }
            TransferFrame::Resume { .. } => {
                debug!("transfer resume ignored: an Accept states where a transfer starts");
            }
        }
    }

    /// Get progress for all active inbound transfers.
    pub fn active_transfers(&self) -> Vec<TransferProgress> {
        self.inbound.read().values().map(InboundTransfer::progress).collect()
    }

    /// Get progress for a specific transfer.
    pub fn transfer_progress(&self, transfer_id: &[u8; 16]) -> Option<TransferProgress> {
        self.inbound.read().get(transfer_id).map(InboundTransfer::progress)
    }

    /// Cancel an active transfer. The progress of an inbound one; an
    /// outbound one is ended by its sender, which tells the receiver.
    pub fn cancel(&self, transfer_id: &[u8; 16]) -> Option<TransferProgress> {
        if self.answered(transfer_id, |answers| answers.ended = Some("cancelled by the sender".into())) {
            return None;
        }
        let mut transfers = self.inbound.write();
        if let Some(mut transfer) = transfers.remove(transfer_id) {
            transfer.status = TransferStatus::Cancelled;
            let progress = transfer.progress();
            // Clean up partial file synchronously (best effort)
            let _ = std::fs::remove_file(&transfer.output_path);
            Some(progress)
        } else {
            None
        }
    }

    /// Evict timed-out transfers.
    pub fn evict_timed_out(&self) -> Vec<[u8; 16]> {
        let mut transfers = self.inbound.write();
        let timed_out: Vec<[u8; 16]> = transfers.iter()
            .filter(|(_, t)| t.is_timed_out())
            .map(|(id, _)| *id)
            .collect();
        for id in &timed_out {
            if let Some(t) = transfers.remove(id) {
                warn!(filename = %t.filename, "transfer timed out — cleaning up");
                let _ = std::fs::remove_file(&t.output_path);
            }
        }
        timed_out
    }
}

// ── Error ──────────────────────────────────────────────────────────

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("file error: {0}")]
    FileError(String),
    #[error("file too large: {size} bytes (max {max})")]
    FileTooLarge { size: u64, max: u64 },
    #[error("peer unreachable: {0}")]
    PeerUnreachable(String),
    #[error("send failed: {0}")]
    SendFailed(String),
    #[error("serialization: {0}")]
    SerializationError(String),
    #[error("invalid chunk: {0}")]
    InvalidChunk(String),
    #[error("integrity error: {0}")]
    IntegrityError(String),
    #[error("incomplete transfer: {received}/{expected} chunks")]
    IncompleteTransfer { received: u32, expected: u32 },
    #[error("transfer cancelled: {0}")]
    Cancelled(String),
    #[error("transfer timed out")]
    TimedOut,
}

// ── Helpers ────────────────────────────────────────────────────────

/// BLAKE3 hash an entire file.
async fn hash_file(path: &Path) -> Result<[u8; 32], TransferError> {
    let mut file = tokio::fs::File::open(path).await
        .map_err(|e| TransferError::FileError(format!("hash open: {e}")))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 65536];
    loop {
        let n = file.read(&mut buf).await
            .map_err(|e| TransferError::FileError(format!("hash read: {e}")))?;
        if n == 0 { break; }
        hasher.update(&buf[..n]);
    }
    Ok(*hasher.finalize().as_bytes())
}

/// Generate a random transfer ID.
fn generate_transfer_id() -> [u8; 16] {
    let mut id = [0u8; 16];
    use rand::RngCore;
    rand::thread_rng().fill_bytes(&mut id);
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: [u8; 16] = [7; 16];
    const CONTENT: &[u8] = b"abcdefghij";
    const CHUNK_SIZE: usize = 4;

    fn offer(chunk_count: u32) -> TransferFrame {
        offer_named("letter.txt", chunk_count)
    }

    fn offer_named(filename: &str, chunk_count: u32) -> TransferFrame {
        TransferFrame::Offer {
            transfer_id: ID,
            sender_peer_key: "sender".into(),
            filename: filename.into(),
            total_size: CONTENT.len() as u64,
            chunk_size: 4,
            chunk_count,
            content_hash: *blake3::hash(CONTENT).as_bytes(),
            media_type: "text/plain".into(),
        }
    }

    fn chunk(index: usize) -> TransferFrame {
        let data = CONTENT.chunks(CHUNK_SIZE).nth(index).expect("the content has the chunk").to_vec();
        TransferFrame::Chunk {
            transfer_id: ID,
            chunk_index: u32::try_from(index).expect("a test's index is small"),
            chunk_hash: *blake3::hash(&data).as_bytes(),
            data,
        }
    }

    #[tokio::test]
    async fn a_repeated_chunk_leaves_the_transfer_intact() {
        let dir = tempfile::tempdir().unwrap();
        let registry = TransferRegistry::new(dir.path().to_path_buf());
        let replies = parking_lot::Mutex::new(Vec::new());
        let reply = |_: &str, frame: TransferFrame| -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
            replies.lock().push(frame);
            Box::pin(async {})
        };

        registry.handle_frame(offer(3), &reply).await;
        // Chunk 0 repeated after it is written, chunk 2 while it waits.
        for index in [0, 0, 2, 2, 1] {
            registry.handle_frame(chunk(index), &reply).await;
        }
        registry.handle_frame(TransferFrame::Fin { transfer_id: ID, final_hash: [0; 32] }, &reply).await;

        let replies = replies.into_inner();
        assert!(!replies.iter().any(|frame| matches!(frame, TransferFrame::Cancel { .. })), "{replies:?}");
        assert!(matches!(replies.last(), Some(TransferFrame::Verify { hash_match: true, .. })), "{replies:?}");
        let written = std::fs::read(dir.path().join(hex::encode(ID)).join("letter.txt")).unwrap();
        assert_eq!(written, CONTENT);
    }

    #[test]
    fn a_chunk_beyond_the_window_is_an_error() {
        let mut transfer = InboundTransfer::new(&offer(1_000), Path::new("unused")).unwrap();
        let data = b"abcd";
        let hash = *blake3::hash(data).as_bytes();
        let last = u32::try_from(REORDER_WINDOW).unwrap() - 1;
        assert!(transfer.receive_chunk(last, &hash, data).unwrap());
        assert!(matches!(transfer.receive_chunk(last + 1, &hash, data), Err(TransferError::InvalidChunk(_))));
        assert_eq!((transfer.chunks_received, transfer.buffered_count()), (1, 1));
    }

    #[tokio::test]
    async fn content_other_than_announced_is_not_kept_as_complete() {
        let dir = tempfile::tempdir().unwrap();
        let mut transfer = InboundTransfer::new(&offer(1), dir.path()).unwrap();
        let data = b"abcd";
        assert!(transfer.receive_chunk(0, blake3::hash(data).as_bytes(), data).unwrap());
        assert!(!transfer.verify().await.unwrap());
        assert!(matches!(transfer.status, TransferStatus::Failed));
        assert!(!dir.path().join(hex::encode(ID)).join("letter.txt").exists());
    }

    #[tokio::test]
    async fn nothing_an_earlier_transfer_left_is_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path().join(hex::encode(ID));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("letter.txt.partial"), [b'x'; 100]).unwrap();
        let mut transfer = InboundTransfer::new(&offer(1), dir.path()).unwrap();
        assert!(transfer.receive_chunk(0, blake3::hash(CONTENT).as_bytes(), CONTENT).unwrap());
        assert!(transfer.verify().await.unwrap());
        assert_eq!(std::fs::read(directory.join("letter.txt")).unwrap(), CONTENT);
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_put_in_place_is_not_complete() {
        let dir = tempfile::tempdir().unwrap();
        // A directory stands where the file is to go.
        std::fs::create_dir_all(dir.path().join(hex::encode(ID)).join("letter.txt")).unwrap();
        let mut transfer = InboundTransfer::new(&offer(1), dir.path()).unwrap();
        assert!(transfer.receive_chunk(0, blake3::hash(CONTENT).as_bytes(), CONTENT).unwrap());
        assert!(matches!(transfer.verify().await, Err(TransferError::FileError(_))));
        assert!(matches!(transfer.status, TransferStatus::Failed));
    }

    #[test]
    fn an_offer_names_a_file_and_no_directory() {
        for filename in ["../letter.txt", "/etc/letter.txt", "a/letter.txt", "letter.txt/", "..", ""] {
            assert!(InboundTransfer::new(&offer_named(filename, 1), Path::new("downloads")).is_none(), "{filename:?}");
        }
    }

    #[test]
    fn an_offer_from_what_is_no_key_is_refused() {
        let mut offer = offer(1);
        if let TransferFrame::Offer { sender_peer_key, .. } = &mut offer {
            // A character of several bytes lies across the sixteenth.
            *sender_peer_key = "sender of name é".into();
        }
        assert!(InboundTransfer::new(&offer, Path::new("unused")).is_none());
    }

    #[tokio::test]
    async fn a_fin_ahead_of_the_last_chunk_costs_the_transfer_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let registry = TransferRegistry::new(dir.path().to_path_buf());
        let replies = parking_lot::Mutex::new(Vec::new());
        let reply = |_: &str, frame: TransferFrame| -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
            replies.lock().push(frame);
            Box::pin(async {})
        };
        let fin = TransferFrame::Fin { transfer_id: ID, final_hash: [0; 32] };
        for frame in [offer(3), chunk(0), chunk(1), fin, chunk(2)] {
            registry.handle_frame(frame, &reply).await;
        }
        let verified: Vec<bool> = replies
            .into_inner()
            .into_iter()
            .filter_map(|frame| match frame {
                TransferFrame::Verify { hash_match, .. } => Some(hash_match),
                _ => None,
            })
            .collect();
        assert_eq!(verified, [true]);
    }

    /// Bytes for `chunks` whole chunks and a part of one more.
    fn content(chunks: usize) -> Vec<u8> {
        (0..chunks * CHUNK_SIZE + 1).map(|at| u8::try_from(at % 251).unwrap()).collect()
    }

    fn outgoing(content: &[u8]) -> Outgoing {
        Outgoing {
            transfer_id: ID,
            sender_peer_key: "sender".into(),
            filename: "letter.txt".into(),
            total_size: content.len() as u64,
            chunk_size: 4,
            chunk_count: u32::try_from(content.len().div_ceil(CHUNK_SIZE)).unwrap(),
            content_hash: *blake3::hash(content).as_bytes(),
            media_type: "text/plain".into(),
        }
    }

    /// Send `outgoing`, whose file holds `content`, between two registries.
    /// `answer` stands between the receiver and the sender: what it returns
    /// of each answer reaches the sender.
    async fn transfer(
        outgoing: &Outgoing,
        content: &[u8],
        dir: &Path,
        answer: impl Fn(TransferFrame) -> Option<TransferFrame>,
    ) -> Result<(), TransferError> {
        let path = dir.join("source");
        std::fs::write(&path, content).unwrap();
        let file = tokio::fs::File::open(&path).await.unwrap();
        let (sender, receiver) = (TransferRegistry::new(dir.join("unused")), TransferRegistry::new(dir.join("downloads")));
        let (sender, receiver, answer) = (&sender, &receiver, &answer);
        outgoing
            .send(sender, file, |frame| async move {
                let answers = parking_lot::Mutex::new(Vec::new());
                receiver
                    .handle_frame(frame, |to, frame| {
                        assert_eq!(to, "sender", "an answer goes to the end that offered");
                        answers.lock().push(frame);
                        Box::pin(async {})
                    })
                    .await;
                for frame in answers.into_inner().into_iter().filter_map(answer) {
                    sender.handle_frame(frame, |_, _| panic!("an answer is not answered")).await;
                }
                Ok(())
            })
            .await
    }

    #[tokio::test]
    async fn a_file_sent_is_the_file_received() {
        let dir = tempfile::tempdir().unwrap();
        let content = content(40);
        transfer(&outgoing(&content), &content, dir.path(), Some).await.unwrap();
        let received = std::fs::read(dir.path().join("downloads").join(hex::encode(ID)).join("letter.txt")).unwrap();
        assert_eq!(received, content);
    }

    #[tokio::test]
    async fn a_file_the_receiver_cannot_verify_is_not_sent() {
        let dir = tempfile::tempdir().unwrap();
        let content = content(3);
        let mut outgoing = outgoing(&content);
        outgoing.content_hash = [0; 32];
        assert!(matches!(transfer(&outgoing, &content, dir.path(), Some).await, Err(TransferError::IntegrityError(_))));
    }

    #[tokio::test]
    async fn a_file_rejected_or_too_large_for_its_receiver_is_not_sent() {
        let content = content(3);
        let reject = |frame| match frame {
            TransferFrame::Accept { transfer_id, .. } => Some(TransferFrame::Reject { transfer_id, reason: "no".into() }),
            other => panic!("no chunk was to be sent: {other:?}"),
        };
        let dir = tempfile::tempdir().unwrap();
        let rejected = transfer(&outgoing(&content), &content, dir.path(), reject).await;
        assert!(matches!(rejected, Err(TransferError::Cancelled(reason)) if reason == "no"));

        let small = |frame| match frame {
            TransferFrame::Accept { transfer_id, start_chunk, .. } => Some(TransferFrame::Accept { transfer_id, start_chunk, max_size: 5 }),
            other => panic!("no chunk was to be sent: {other:?}"),
        };
        let too_large = transfer(&outgoing(&content), &content, dir.path(), small).await;
        assert!(matches!(too_large, Err(TransferError::FileTooLarge { max: 5, .. })));
    }

    #[tokio::test(start_paused = true)]
    async fn a_sender_stays_within_its_credit_and_gives_up_on_a_silent_receiver() {
        let dir = tempfile::tempdir().unwrap();
        let content = content(40);
        let path = dir.path().join("source");
        std::fs::write(&path, &content).unwrap();
        let file = tokio::fs::File::open(&path).await.unwrap();
        let registry = TransferRegistry::new(dir.path().to_path_buf());
        let chunks = std::sync::atomic::AtomicU64::new(0);
        let (sender, sent_chunks) = (&registry, &chunks);
        // Accepts, and says nothing more.
        let sent = outgoing(&content)
            .send(sender, file, |frame| async move {
                match frame {
                    TransferFrame::Offer { .. } => {
                        assert!(sender.answered(&ID, |answers| answers.accepted = Some((0, 0))));
                    }
                    TransferFrame::Chunk { .. } => {
                        sent_chunks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    other => panic!("not to be sent: {other:?}"),
                }
                Ok(())
            })
            .await;
        assert!(matches!(sent, Err(TransferError::TimedOut)));
        assert_eq!(chunks.into_inner(), DEFAULT_CREDITS);
        assert!(registry.outbound.read().is_empty(), "a transfer that is over is not tracked");
    }

    #[test]
    fn an_offer_of_no_chunks_is_not_a_panic() {
        assert!(InboundTransfer::new(&offer(0), Path::new("unused")).is_some());
    }
}
