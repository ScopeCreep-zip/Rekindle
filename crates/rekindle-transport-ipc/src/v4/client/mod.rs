//! IPC bus client — connects to a server, performs Noise IK handshake,
//! spawns per-connection lane tasks via `io::connection`, exposes typed
//! send/recv API.
//!
//! Send operations (`send_request`, `send_bulk`, etc.) take `&self` —
//! multiple concurrent sends are safe. Recv operations (`recv`, `recv_bulk`)
//! take `&self` — concurrent send+recv is safe via internal Mutex.

pub mod types;
pub mod send;
pub mod recv;

pub use types::*;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use parking_lot::Mutex;
use tokio::sync::mpsc;

use crate::v4::config::SessionConfig;
use crate::v4::io::connection::{self, ArenaBootstrap, ConnectionParams, ConnectionRuntime};
use crate::v4::router::{ConnectionInfo, ConnectionPhase, Delivery, FrameRouter, Refused};
use crate::v4::session::handshake::{bind_credentials, dialler_handshake, HandshakeConfig, HandshakeError};
use crate::v4::session::SessionRole;
use crate::v4::socket::{self, PeerCredentials};
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::outbound::OutboundFrame;

use send::SendState;
use recv::InboundReceiver;

impl From<HandshakeError> for ClientError {
    fn from(e: HandshakeError) -> Self {
        Self::Handshake(e)
    }
}

// ── ClientRouter ────────────────────────────────────────────────

struct ClientRouter {
    inbound_tx: mpsc::Sender<Inbound>,
    pending_acks: Arc<Mutex<HashMap<uuid::Uuid, send::AckWaiter>>>,
    pending_bulk: Arc<Mutex<HashMap<u8, send::BulkWaiter>>>,
    pending_replies: Arc<Mutex<HashMap<uuid::Uuid, ReplySender>>>,
    #[cfg(target_os = "linux")]
    arena_write_handler: Arc<parking_lot::Mutex<Option<Box<dyn Fn(&crate::v4::router::ConnectionInfo, &crate::v4::streaming::shared_arena::SharedMemRef, &[u8]) + Send + Sync>>>>,
}

impl ClientRouter {
    /// Hand `inbound` to the application's queue (`IpcClient::recv`), or
    /// refuse it: `BackpressureExhausted` when the application has let the
    /// queue fill, `RouteDenied` when it has dropped its receiver.
    fn deliver(&self, inbound: Inbound) -> Delivery {
        self.inbound_tx.try_send(inbound).map_err(|error| {
            Refused(match error {
                mpsc::error::TrySendError::Full(_) => FailureCode::BackpressureExhausted,
                mpsc::error::TrySendError::Closed(_) => FailureCode::RouteDenied,
            })
        })
    }

    /// Hand the application a delivery nothing was waiting for. The peer
    /// expects no answer to it, so one the queue cannot take is logged.
    fn deliver_unawaited(&self, info: &ConnectionInfo, inbound: Inbound) {
        if let Err(Refused(code)) = self.deliver(inbound) {
            tracing::warn!(session_id = %info.session_id, ?code, "client: unawaited delivery dropped");
        }
    }
}

impl FrameRouter for ClientRouter {
    fn on_request(&self, _info: &ConnectionInfo, message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.deliver(Inbound::Request { message_id, sender_clearance, payload })
    }

    fn on_notify(&self, _info: &ConnectionInfo, message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.deliver(Inbound::Notify { message_id, sender_clearance, payload })
    }

    fn on_publish(&self, _info: &ConnectionInfo, subscription_id: uuid::Uuid, topic_hash: &[u8; 32], event_seq: u32, payload: Bytes) -> Delivery {
        self.deliver(Inbound::Publish { subscription_id, topic_hash: *topic_hash, event_seq, payload })
    }

    fn on_reply(&self, info: &ConnectionInfo, reply_message_id: uuid::Uuid, correlation_id: uuid::Uuid, status_phase: u32, payload: Bytes) {
        if let Some(reply_tx) = self.pending_replies.lock().remove(&correlation_id) {
            let _ = reply_tx.send(Ok(ReplyPayload { payload, status_phase }));
            return;
        }
        if let Some(waiter) = self.pending_acks.lock().remove(&correlation_id) {
            let _ = waiter.tx.send(Ok(()));
        }
        self.deliver_unawaited(info, Inbound::Reply { message_id: reply_message_id, correlation_id, status_phase, payload });
    }

    fn on_reject(&self, info: &ConnectionInfo, rejected_message_id: uuid::Uuid, reason_code: FailureCode, detail: &str) {
        if let Some(reply_tx) = self.pending_replies.lock().remove(&rejected_message_id) {
            let _ = reply_tx.send(Err(RequestReplyError::Rejected { reason_code, detail: detail.to_owned() }));
            self.pending_acks.lock().remove(&rejected_message_id);
            return;
        }
        if let Some(waiter) = self.pending_acks.lock().remove(&rejected_message_id) {
            let _ = waiter.tx.send(Err(SendError::Rejected { reason_code, detail: detail.to_owned() }));
            return;
        }
        self.deliver_unawaited(info, Inbound::Reject { rejected_message_id, reason_code, detail: detail.to_owned() });
    }

    // Inbound transfers reach the application on the bulk channel, chunks
    // and end alike (`recv_bulk`, `recv_bulk_chunk`).
    fn on_bulk_complete(&self, _info: &ConnectionInfo, _stream_id: u8, _transfer_id: uuid::Uuid, _total_bytes: u64, _total_chunks: u32) {}

    fn on_bulk_failed(&self, _info: &ConnectionInfo, _stream_id: u8, _transfer_id: uuid::Uuid, _reason: &str) {}

    /// Our transfer on `stream_id` acknowledged: its waiter resolves, when
    /// the acknowledgement names the transfer it waits for.
    fn on_bulk_acknowledged(&self, _info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32) {
        let mut pending = self.pending_bulk.lock();
        let awaited = pending.get(&stream_id).is_some_and(|waiter| waiter.transfer_id == transfer_id);
        match awaited.then(|| pending.remove(&stream_id)).flatten() {
            Some(waiter) => {
                let _ = waiter.tx.send(Ok(BulkDelivered {
                    bytes_transferred: total_bytes,
                    duration: crate::v4::clock::now().saturating_duration_since(waiter.started_at),
                    chunks: u64::from(total_chunks),
                }));
            }
            None => tracing::warn!(stream_id, %transfer_id, "client: STREAM_ACK for no transfer awaiting it"),
        }
    }

    /// Our transfer on `stream_id` refused by the peer: its waiter resolves
    /// with the peer's reason.
    fn on_bulk_refused(&self, _info: &ConnectionInfo, stream_id: u8, reason_code: FailureCode, chunk_index: u32, detail: &str) {
        if let Some(waiter) = self.pending_bulk.lock().remove(&stream_id) {
            let error = if reason_code == FailureCode::ContentHashMismatch {
                BulkError::IntegrityFailed
            } else {
                BulkError::PeerRejected { reason: format!("{reason_code:?} at chunk {chunk_index}: {detail}") }
            };
            let _ = waiter.tx.send(Err(error));
        }
    }

    fn on_bulk_chunk(&self, _info: &ConnectionInfo, _stream_id: u8, _chunk_index: u32, _data: &[u8]) {}

    fn on_ack(&self, _info: &ConnectionInfo, message_ids: &[uuid::Uuid]) {
        let mut pending = self.pending_acks.lock();
        for id in message_ids {
            if let Some(waiter) = pending.remove(id) { let _ = waiter.tx.send(Ok(())); }
        }
    }

    fn on_connection_state_change(&self, info: &ConnectionInfo, old_phase: ConnectionPhase, new_phase: ConnectionPhase) {
        tracing::info!(conn_id = info.conn_id, %old_phase, %new_phase, "client state change");
    }

    fn on_arena_write(&self, info: &ConnectionInfo, shmref: &crate::v4::streaming::shared_arena::SharedMemRef, data: &[u8]) {
        #[cfg(target_os = "linux")]
        {
            let guard = self.arena_write_handler.lock();
            if let Some(ref handler) = *guard {
                handler(info, shmref, data);
                return;
            }
        }
        self.deliver_unawaited(info, Inbound::ArenaWrite { shmref: *shmref, data: data.to_vec() });
    }

    fn on_dmabuf_ref(
        &self,
        info: &ConnectionInfo,
        dmabuf: &crate::v4::streaming::dmabuf::DmaBufRef,
        buffer: std::os::unix::io::OwnedFd,
        fence: Option<std::os::unix::io::OwnedFd>,
    ) {
        self.deliver_unawaited(info, Inbound::DmaBuf { dmabuf: *dmabuf, buffer, fence });
    }
}

// ── ClientGuard ─────────────────────────────────────────────────

/// Ends the client's connection when the client is dropped without
/// `shutdown`: stops the read task and cancels the lanes.
struct ClientGuard {
    cancel: tokio_util::sync::CancellationToken,
    read_halt: crate::v4::io::read_task::ReadHalt,
}

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.read_halt.halt();
        self.cancel.cancel();
    }
}

// ── IpcClient ───────────────────────────────────────────────────

pub struct IpcClient {
    send_state: SendState,
    recv_state: InboundReceiver,
    session_id: uuid::Uuid,
    agreed_clearance: Clearance,
    active_capabilities: CapabilityBits,
    phase: Arc<Mutex<ClientPhase>>,
    /// Cancelled once the session has ended and `phase` says so.
    ended: tokio_util::sync::CancellationToken,
    guard: ClientGuard,
    /// Connection runtime — owns uring thread handles, shutdown eventfd,
    /// socket fd. Consumed by shutdown() to join threads cleanly.
    runtime: Option<ConnectionRuntime>,
    #[cfg(target_os = "linux")]
    streaming_sender: Option<crate::v4::streaming::send::StreamingSender>,
    #[cfg(target_os = "linux")]
    arena_write_handler: Arc<parking_lot::Mutex<Option<Box<dyn Fn(&crate::v4::router::ConnectionInfo, &crate::v4::streaming::shared_arena::SharedMemRef, &[u8]) + Send + Sync>>>>,
}

impl IpcClient {
    pub async fn connect(
        path: &Path,
        server_public_key: &[u8; 32],
        client_keypair: &snow::Keypair,
        config: SessionConfig,
        handshake_config: HandshakeConfig,
    ) -> Result<Self, ClientError> {
        use crate::v4::clock::now;
        let mut setup = crate::v4::io::setup::SetupClock::start("dialler", now());
        let mut stream = tokio::net::UnixStream::connect(path).await
            .map_err(ClientError::Connect)?;
        setup.stage("connected", now());

        let local_creds = PeerCredentials::local();
        let (peer_creds, prologue) = bind_credentials(&stream, local_creds)?;
        // The listener's user, before anything is sent to it.
        if !handshake_config.listener_uid.admits(local_creds, peer_creds) {
            return Err(ClientError::ListenerUidDisallowed { uid: peer_creds.uid });
        }

        socket::apply_socket_options(&stream, Some(config.socket_buffer_bytes), Some(config.socket_buffer_bytes));

        let hr = dialler_handshake(&mut stream, client_keypair, server_public_key, handshake_config, &prologue).await?;
        setup.stage("handshake", now());

        let session_id = hr.session_id;
        let agreed_clearance = hr.agreed_clearance;
        let active_capabilities = hr.active_capabilities;
        let remote_peer_id = hr.remote_peer_id;
        let encoder = Arc::new(hr.encoder);

        // Shared-memory streaming: the listener's offer of a sidechannel,
        // with its arena's fds queued on it, then this end's own arena for
        // what it streams to the listener.
        #[cfg(target_os = "linux")]
        let client_sidechannel = if active_capabilities.contains(CapabilityBits::SHARED_ARENA) {
            crate::v4::streaming::sidechannel::accept_from_stream(&stream).await.map_err(ClientError::Sidechannel)?.map(Arc::new)
        } else {
            None
        };
        #[cfg(target_os = "linux")]
        setup.stage("sidechannel accepted", now());
        #[cfg(target_os = "linux")]
        let pending_arena_fds = client_sidechannel.as_deref().and_then(|sidechannel| {
            sidechannel.recv_arena_fds().inspect_err(|error| tracing::warn!(%error, "arena: the listener's fds not received")).ok()
        });
        #[cfg(target_os = "linux")]
        setup.stage("listener's arena fds received", now());
        #[cfg(target_os = "linux")]
        let offered = client_sidechannel.as_deref().and_then(|sidechannel| offer_arena(&config, sidechannel));
        #[cfg(target_os = "linux")]
        setup.stage("arena offered", now());
        #[cfg(target_os = "linux")]
        let arena_bootstrap = ArenaBootstrap {
            offered: offered.iter().cloned().collect(),
            pending_fds: pending_arena_fds,
            sidechannel: client_sidechannel.clone(),
        };
        #[cfg(not(target_os = "linux"))]
        let arena_bootstrap = ArenaBootstrap::default();

        let std_stream = stream.into_std().map_err(ClientError::Connect)?;
        let owned_fd = Arc::new(std_stream);

        // Phase 1: prepare connection
        let mut prepared = connection::prepare_connection(
            ConnectionParams {
                owned_fd: Arc::clone(&owned_fd),
                encoder, decoder: hr.decoder,
                secret: hr.secret,
                keys: hr.keys, handshake_hash: hr.handshake_hash,
                role: SessionRole::Dialler,
                agreed_aead: hr.agreed_aead,
                session_id, conn_id: 0,
                local_peer_id: hr.local_peer_id, remote_peer_id,
                principal: None,
                peer_credentials: peer_creds,
                agreed_clearance, active_capabilities,
                class: hr.class,
                config: config.clone(),
                thread_name_prefix: "rti-v4-client".into(),
            },
            arena_bootstrap,
        );
        setup.stage("prepared, I/O threads spawned", now());

        // Construct client router + send/recv state using outbound_tx from prepared
        let (inbound_tx, inbound_rx) = mpsc::channel(config.queues.inbound);
        let (bulk_chunk_tx, bulk_chunk_rx) = mpsc::channel(config.queues.delivery);

        let pending_acks = Arc::new(Mutex::new(HashMap::new()));
        let pending_bulk = Arc::new(Mutex::new(HashMap::new()));
        let pending_replies = Arc::new(Mutex::new(HashMap::new()));

        #[cfg(target_os = "linux")]
        let arena_write_handler: Arc<parking_lot::Mutex<Option<Box<dyn Fn(&crate::v4::router::ConnectionInfo, &crate::v4::streaming::shared_arena::SharedMemRef, &[u8]) + Send + Sync>>>> =
            Arc::new(parking_lot::Mutex::new(None));

        let client_router = Arc::new(ClientRouter {
            inbound_tx,
            pending_acks: Arc::clone(&pending_acks),
            pending_bulk: Arc::clone(&pending_bulk),
            pending_replies: Arc::clone(&pending_replies),
            #[cfg(target_os = "linux")]
            arena_write_handler: Arc::clone(&arena_write_handler),
        });

        let send_state = SendState {
            outbound_tx: prepared.outbound_tx.clone(),
            command_tx: prepared.command_tx.clone(),
            bulk_sender: prepared.bulk_sender.clone(),
            pending_acks, pending_bulk, pending_replies,
            phase: Arc::new(Mutex::new(ClientPhase::Ready)),
            agreed_clearance,
            drain: config.deadlines.drain,
        };

        let recv_state = InboundReceiver::new(inbound_rx, bulk_chunk_rx, prepared.data_command_tx.clone());

        let phase = Arc::clone(&send_state.phase);
        let cancel_token = tokio_util::sync::CancellationToken::new();
        let read_halt = prepared.read_halt.clone();

        // Bulk data bridge: Data lane → bulk_chunk_tx for client recv API
        let bulk_data_rx = prepared.bulk_data_rx.take()
            .expect("bulk_data_rx already taken");
        tokio::spawn(async move {
            let mut bulk_data_rx = bulk_data_rx;
            while let Some(signal) = bulk_data_rx.recv().await {
                if let crate::v4::io::control_loop::BulkDataSignal::Chunk { data, .. } = &signal {
                    crate::v4::bulk::counters::DIAG_RECV_DELIVERED_BYTES
                        .fetch_add(data.len() as u64, std::sync::atomic::Ordering::Relaxed);
                    crate::v4::bulk::counters::DIAG_RECV_DELIVERED_FRAMES
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                if bulk_chunk_tx.send(BulkChunk::from_signal(signal)).await.is_err() {
                    break;
                }
            }
        });

        // Phase 2: spawn lane tasks with the real router
        let runtime = connection::spawn_lanes(prepared, client_router);
        setup.stage("lanes spawned", now());
        setup.finish(0);
        let lane_cancel = runtime.lane_cancel.clone();

        // Phase transition task — sets ClientPhase::Closed when lanes exit
        let phase_shutdown = Arc::clone(&phase);
        let shutdown_lane_cancel = lane_cancel.clone();
        let child_cancel = cancel_token.child_token();
        let ended = tokio_util::sync::CancellationToken::new();
        let phase_ended = ended.clone();
        tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = child_cancel.cancelled() => {}
                _ = shutdown_lane_cancel.cancelled() => {}
            }
            *phase_shutdown.lock() = ClientPhase::Closed;
            // After the phase is set: whoever is woken reads it closed.
            phase_ended.cancel();
        });

        #[cfg(target_os = "linux")]
        let streaming_sender = offered.map(|offered| {
            // The session's first outbound frame: its queue is empty.
            let queued = offered.setup().map(|setup| send_state.outbound_tx.send(setup));
            if !matches!(queued, Some(Ok(()))) {
                tracing::warn!(?queued, "client arena: ArenaSetup not sent, streaming inline");
                offered.refuse();
            }
            crate::v4::streaming::send::StreamingSender::new(
                Some(offered), 0, client_sidechannel.clone(), send_state.outbound_tx.clone(),
            )
        });

        Ok(Self {
            send_state,
            recv_state,
            session_id,
            agreed_clearance,
            active_capabilities,
            phase,
            ended,
            guard: ClientGuard { cancel: cancel_token, read_halt },
            runtime: Some(runtime),
            #[cfg(target_os = "linux")]
            streaming_sender,
            #[cfg(target_os = "linux")]
            arena_write_handler,
        })
    }

    pub fn session_id(&self) -> uuid::Uuid { self.session_id }
    pub fn agreed_clearance(&self) -> Clearance { self.agreed_clearance }
    pub fn active_capabilities(&self) -> CapabilityBits { self.active_capabilities }
    pub fn phase(&self) -> ClientPhase { *self.phase.lock() }

    /// Completes when the session has ended, whichever end ended it and
    /// however: [`Self::phase`] is terminal from then. At once for a
    /// session already over.
    pub async fn closed(&self) {
        self.ended.cancelled().await;
    }

    #[cfg(target_os = "linux")]
    pub fn streaming_sender(&self) -> Option<&crate::v4::streaming::send::StreamingSender> {
        self.streaming_sender.as_ref()
    }

    /// Set a zero-copy callback for inbound streaming arena writes.
    /// The callback receives `&[u8]` directly from the mmap'd SharedArena.
    /// Zero copy. The transport sends SlotRelease after callback returns.
    /// The callback runs on the Handoff lane tokio task — do not block.
    /// Call this before any ArenaWrite frames arrive (immediately after connect).
    /// If not set, each write is copied out and delivered by `recv` as
    /// `Inbound::ArenaWrite`.
    #[cfg(target_os = "linux")]
    pub fn set_arena_write_handler<F>(&self, handler: F)
    where
        F: Fn(&crate::v4::router::ConnectionInfo, &crate::v4::streaming::shared_arena::SharedMemRef, &[u8]) + Send + Sync + 'static,
    {
        *self.arena_write_handler.lock() = Some(Box::new(handler));
    }

    pub async fn send_request(&self, payload: &[u8], ack_timeout: Duration) -> Result<SendDelivered, SendError> {
        self.send_state.send_request(payload, ack_timeout).await
    }
    pub async fn request_reply(&self, payload: &[u8], timeout: Duration) -> Result<ReplyPayload, RequestReplyError> {
        self.send_state.request_reply(payload, timeout).await
    }
    pub async fn send_notify(&self, payload: &[u8]) -> Result<(), ClientError> {
        self.send_state.send_notify(payload).await
    }
    /// Send `payload` as a transfer on `stream_id`. The payload is shared
    /// with the transport, not copied: a `Vec<u8>` converts into it without
    /// a copy.
    pub async fn send_bulk(&self, stream_id: u8, payload: bytes::Bytes, ack_timeout: Duration) -> Result<BulkDelivered, BulkError> {
        self.send_state.send_bulk(stream_id, payload, ack_timeout).await
    }
    /// Rotate the session's keys: resolves once both ends use the next
    /// epoch's. The peer's answer is due within the transport's own
    /// deadline, after which the session ends.
    ///
    /// # Errors
    ///
    /// `ConnectionNotActive` or `ConnectionLost`; `Refused` with why the
    /// rotation did not start or complete.
    pub async fn rotate_keys(&self) -> Result<(), RotateError> {
        self.send_state.rotate_keys().await
    }
    pub async fn cancel_bulk(&self, stream_id: u8) {
        self.send_state.cancel_bulk(stream_id).await;
    }
    pub async fn recv(&self) -> Option<Inbound> { self.recv_state.recv().await }
    pub async fn recv_bulk_chunk(&self) -> Option<BulkChunk> { self.recv_state.recv_bulk_chunk().await }
    pub async fn recv_bulk(&self) -> Option<(u8, Result<Vec<u8>, BulkError>)> { self.recv_state.recv_bulk().await }
    /// Abandon the peer's inbound transfer on `stream_id`; see
    /// [`recv::InboundReceiver::abandon_bulk`].
    ///
    /// # Errors
    ///
    /// `ConnectionClosed` when the connection's lanes have ended.
    pub async fn abandon_bulk(&self, stream_id: u8) -> Result<(), ClientError> { self.recv_state.abandon_bulk(stream_id).await }

    pub async fn send_raw_outbound(&self, frame: OutboundFrame) -> Result<(), ClientError> {
        self.send_state.outbound_tx.send_when_room(frame).await.map_err(ClientError::from)
    }

    pub async fn shutdown(mut self) {
        tracing::info!(session_id = %self.session_id, "IpcClient::shutdown: sending GOODBYE");
        let goodbye_result = self.send_state.send_goodbye().await;
        tracing::debug!(
            session_id = %self.session_id,
            goodbye_ok = goodbye_result.is_ok(),
            "IpcClient::shutdown: GOODBYE sent, awaiting lane drain"
        );

        // The lanes end when the peer's GOODBYE arrives or the Control
        // lane's own drain deadline passes; this wait is the bound on a
        // lane that does neither.
        if let Some(ref runtime) = self.runtime {
            let lc = runtime.lane_cancel.clone();
            tokio::select! {
                _ = lc.cancelled() => {
                    tracing::debug!(session_id = %self.session_id, "IpcClient::shutdown: lanes cancelled cleanly");
                }
                () = tokio::time::sleep(self.send_state.drain) => {
                    tracing::warn!(session_id = %self.session_id, "client shutdown: drain timeout — forcing close");
                    self.guard.cancel.cancel();
                }
            }
        }

        drop(self.send_state);
        tracing::debug!(session_id = %self.session_id, "IpcClient::shutdown: send_state dropped");

        // Stop the read task, join both I/O threads, close the socket.
        if let Some(runtime) = self.runtime.take() {
            tracing::debug!(session_id = %self.session_id, "IpcClient::shutdown: joining I/O threads");
            connection::shutdown_connection(runtime).await;
        }
        tracing::info!(session_id = %self.session_id, "IpcClient::shutdown: complete");
    }
}

impl std::fmt::Debug for IpcClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IpcClient")
            .field("session_id", &self.session_id)
            .field("phase", &*self.phase.lock())
            .finish_non_exhaustive()
    }
}

// ── Arena helpers (client side) ─────────────────────────────────

/// Create the arena this end writes and pass its fds to the listener on
/// `sidechannel`; `None`, streaming inline, when either fails.
#[cfg(target_os = "linux")]
fn offer_arena(
    config: &SessionConfig,
    sidechannel: &crate::v4::streaming::sidechannel::SideChannel,
) -> Option<crate::v4::streaming::send::OfferedArena> {
    use crate::v4::streaming::shared_arena::SharedArena;
    let arena = SharedArena::create(config.arena_slot_size, config.arena_slot_count, config.arena_integrity_check)
        .inspect_err(|error| tracing::warn!(?error, "client arena: create failed"))
        .ok()?;
    sidechannel
        .send_arena_fds(arena.arena_fd(), arena.states_fd())
        .inspect_err(|error| tracing::warn!(%error, "client arena: fds not queued"))
        .ok()?;
    Some(crate::v4::streaming::send::OfferedArena::new(arena))
}
