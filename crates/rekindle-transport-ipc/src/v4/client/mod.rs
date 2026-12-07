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
pub mod subscribe;

pub use subscribe::{Event, SubscribeError, Subscription};
pub use types::*;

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
use crate::v4::stream::flow_control::HeldBuf;
#[cfg(target_os = "linux")]
use crate::v4::streaming::send::OfferedArena;
use crate::v4::streaming::{SharedMemRef, SlotData};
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

/// What an application sets to be called by the client's router. The
/// router takes its own handle on what is set and calls it with the lock
/// let go, so a call may set another in its place.
type Set<F> = Arc<Mutex<Option<Arc<F>>>>;

/// An application's handler of inbound arena writes
/// (`IpcClient::set_arena_write_handler`).
#[cfg(target_os = "linux")]
type ArenaWriteHandler = dyn Fn(&ConnectionInfo, &SharedMemRef, SlotData<'_>) + Send + Sync;

/// An application's answer to whether it holds content
/// (`IpcClient::set_content_holder`).
type ContentHolder = dyn Fn(&[u8; 32], u64) -> bool + Send + Sync;

/// An application's answer to whether it still holds what an earlier
/// connection gave it of a transfer (`IpcClient::set_resume_holder`).
type ResumeHolder = dyn Fn(uuid::Uuid, crate::v4::stream::resume::Held) -> bool + Send + Sync;

// ── ClientRouter ────────────────────────────────────────────────

struct ClientRouter {
    inbound_tx: mpsc::Sender<Inbound>,
    /// The client's calls awaiting their answers: settled here, where the
    /// session hands its router the peer's answers.
    calls: Arc<send::Calls>,
    content_holder: Set<ContentHolder>,
    resume_holder: Set<ResumeHolder>,
    #[cfg(target_os = "linux")]
    arena_write_handler: Set<ArenaWriteHandler>,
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
    /// A request goes to the application's queue with its answer. One the
    /// queue does not take is not taken: its answer is given back by the
    /// queue and refuses it.
    fn on_request(&self, _info: &ConnectionInfo, request: crate::v4::router::Request) -> Delivery {
        let (reason, untaken) = match self.inbound_tx.try_send(Inbound::Request(request)) {
            Ok(()) => return Ok(()),
            Err(mpsc::error::TrySendError::Full(untaken)) => (FailureCode::BackpressureExhausted, untaken),
            Err(mpsc::error::TrySendError::Closed(untaken)) => (FailureCode::RouteDenied, untaken),
        };
        let Inbound::Request(request) = untaken else { return Err(Refused(reason)) };
        Err(request.answer.refuse(reason))
    }

    fn on_notify(&self, _info: &ConnectionInfo, message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.deliver(Inbound::Notify { message_id, sender_clearance, payload })
    }

    /// An event reaches the subscriptions that asked for its topic
    /// (`Subscription::recv`). It is taken whether or not one still does:
    /// an event published before an UNSUBSCRIBE reached the peer is not
    /// the peer's fault.
    fn on_publish(&self, _info: &ConnectionInfo, topic_hash: &[u8; 32], event_seq: u32, _sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.calls.subscribed.published(topic_hash, event_seq, &payload);
        Ok(())
    }

    fn on_subscribed(&self, _info: &ConnectionInfo, subscription_id: uuid::Uuid, topics: &mut dyn Iterator<Item = [u8; 32]>) {
        self.calls.subscribed.registered(subscription_id, topics);
    }

    fn on_subscription_refused(&self, _info: &ConnectionInfo, subscription_id: uuid::Uuid, reason: FailureCode) {
        self.calls.subscribed.refused(subscription_id, reason);
    }

    fn on_unsubscribed(&self, _info: &ConnectionInfo, subscription_id: uuid::Uuid) {
        self.calls.subscribed.unsubscribed(subscription_id);
    }

    /// An answer is its call's and nobody else's: the application is not
    /// given one to match to a request itself. One that names no call of
    /// this end's settles nothing, and the session goes on.
    fn on_reply(&self, info: &ConnectionInfo, reply_message_id: uuid::Uuid, correlation_id: uuid::Uuid, status_phase: u32, payload: Bytes) {
        if !self.calls.answered(correlation_id, status_phase, &payload) {
            tracing::debug!(
                session_id = %info.session_id, reply = %reply_message_id, request = %correlation_id,
                "client: a reply to no call of this end's: dropped"
            );
        }
    }

    fn on_reject(&self, info: &ConnectionInfo, rejected_message_id: uuid::Uuid, reason_code: FailureCode, detail: &str) {
        if !self.calls.rejected(rejected_message_id, reason_code, detail) {
            self.deliver_unawaited(info, Inbound::Reject { rejected_message_id, reason_code, detail: detail.to_owned() });
        }
    }

    // Inbound transfers reach the application on the bulk channel, chunks,
    // suspensions and end alike (`recv_bulk`, `recv_bulk_chunk`).
    fn on_bulk_complete(&self, _info: &ConnectionInfo, _stream_id: u8, _transfer_id: uuid::Uuid, _total_bytes: u64, _total_chunks: u32) {}

    fn on_bulk_failed(&self, _info: &ConnectionInfo, _stream_id: u8, _transfer_id: uuid::Uuid, _reason: &str) {}

    fn on_bulk_suspended(&self, _info: &ConnectionInfo, _stream_id: u8, _transfer_id: uuid::Uuid, _held: crate::v4::stream::resume::Held) {}

    /// The application's holder says whether it still has what an earlier
    /// connection gave it of the transfer; with none set, it has not: what
    /// a client's own receiver assembled ended with that connection.
    fn on_bulk_resume(&self, _info: &ConnectionInfo, _stream_id: u8, transfer_id: uuid::Uuid, held: crate::v4::stream::resume::Held) -> Delivery {
        let holder = self.resume_holder.lock().clone();
        match holder {
            Some(holds) if holds(transfer_id, held) => Ok(()),
            Some(_) | None => Err(Refused(FailureCode::TransferIdUnknown)),
        }
    }

    fn on_bulk_held(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, held: crate::v4::stream::resume::Held) {
        self.deliver_unawaited(info, Inbound::TransferHeld { stream_id, transfer_id, held });
    }

    /// Our transfer on `stream_id` acknowledged: its waiter resolves, when
    /// the acknowledgement names the transfer it waits for.
    fn on_bulk_acknowledged(&self, _info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32) {
        if !self.calls.transfer_acknowledged(stream_id, transfer_id, total_bytes, total_chunks) {
            tracing::warn!(stream_id, %transfer_id, "client: STREAM_ACK for no transfer awaiting it");
        }
    }

    /// Our transfer on `stream_id` refused by the peer: its waiter resolves
    /// with the peer's reason, when the refusal is of the transfer it
    /// waits for.
    fn on_bulk_refused(
        &self,
        _info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: Option<uuid::Uuid>,
        reason_code: FailureCode,
        chunk_index: u32,
        detail: &str,
    ) {
        if !self.calls.transfer_refused(stream_id, transfer_id, reason_code, chunk_index, detail) {
            tracing::debug!(stream_id, ?transfer_id, ?reason_code, "client: STREAM_NACK for no transfer awaiting it");
        }
    }

    fn on_bulk_chunk(&self, _info: &ConnectionInfo, _stream_id: u8, _transfer_id: uuid::Uuid, _chunk_index: u32, _data: HeldBuf) {}

    /// The application's holder says whether the content is held; with
    /// none set, it is not.
    fn on_bulk_reference(&self, _info: &ConnectionInfo, _stream_id: u8, _transfer_id: uuid::Uuid, content_hash: &[u8; 32], total_bytes: u64) -> Delivery {
        let holder = self.content_holder.lock().clone();
        match holder {
            Some(holds) if holds(content_hash, total_bytes) => Ok(()),
            Some(_) | None => Err(Refused(FailureCode::DedupCacheMiss)),
        }
    }

    fn on_content_revoked(&self, info: &ConnectionInfo, content_hash: &[u8; 32]) {
        self.deliver_unawaited(info, Inbound::ContentRevoked { content_hash: *content_hash });
    }

    fn on_ack(&self, _info: &ConnectionInfo, message_ids: &mut dyn Iterator<Item = uuid::Uuid>) {
        self.calls.acknowledged(message_ids);
    }

    fn on_connection_state_change(&self, info: &ConnectionInfo, old_phase: ConnectionPhase, new_phase: ConnectionPhase) {
        tracing::info!(conn_id = info.conn_id, %old_phase, %new_phase, "client state change");
    }

    /// Everything awaited of the session ends with it, told how it ended.
    fn on_session_ended(&self, _info: &ConnectionInfo, outcome: &crate::v4::io::read_task::SessionOutcome) {
        self.calls.session_ended(outcome);
    }

    fn on_arena_write(&self, info: &ConnectionInfo, shmref: &SharedMemRef, data: SlotData<'_>) {
        #[cfg(target_os = "linux")]
        {
            let handler = self.arena_write_handler.lock().clone();
            if let Some(handler) = handler {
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
    /// The session's sending state (`io::connection::ConnectionPrepared::send`).
    send_state: Arc<SendState>,
    recv_state: InboundReceiver,
    session_id: uuid::Uuid,
    agreed_clearance: Clearance,
    active_capabilities: CapabilityBits,
    phase: Arc<Mutex<ClientPhase>>,
    /// Cancelled once the session has ended and `phase` says so.
    ended: tokio_util::sync::CancellationToken,
    /// How the session ended, once its Control lane has judged it.
    outcome: tokio::sync::watch::Receiver<Option<crate::v4::io::read_task::SessionOutcome>>,
    guard: ClientGuard,
    /// Connection runtime — owns uring thread handles, shutdown eventfd,
    /// socket fd. Consumed by shutdown() to join threads cleanly.
    runtime: Option<ConnectionRuntime>,
    content_holder: Set<ContentHolder>,
    resume_holder: Set<ResumeHolder>,
    /// Publishes this end's events to the peer, where it subscribed.
    publisher: crate::v4::topics::Publisher,
    /// Room for events in each subscription (`config::Queues::events`).
    events: usize,
    #[cfg(target_os = "linux")]
    streaming_sender: Option<crate::v4::streaming::send::StreamingSender>,
    #[cfg(target_os = "linux")]
    arena_write_handler: Set<ArenaWriteHandler>,
}

impl IpcClient {
    pub async fn connect(
        path: &Path,
        server_public_key: &[u8; 32],
        client_keypair: &crate::v4::crypto::noise::StaticKeypair,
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
        let offered = client_sidechannel.as_deref().and_then(|sidechannel| {
            OfferedArena::offer(&config, sidechannel).inspect_err(|error| tracing::warn!(%error, "streaming inline")).ok()
        });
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

        // The session's sending state and the calls it awaits answers to,
        // made with the connection: this client's own, and what its
        // router settles from.
        let send_state = Arc::clone(&prepared.send);
        let calls = Arc::clone(&send_state.calls);
        let phase = Arc::clone(&calls.phase);

        let content_holder: Set<ContentHolder> = Arc::new(Mutex::new(None));
        let resume_holder: Set<ResumeHolder> = Arc::new(Mutex::new(None));
        let publisher = prepared.publisher.clone();
        #[cfg(target_os = "linux")]
        let arena_write_handler: Set<ArenaWriteHandler> = Arc::new(Mutex::new(None));

        let client_router = Arc::new(ClientRouter {
            inbound_tx,
            calls,
            content_holder: Arc::clone(&content_holder),
            resume_holder: Arc::clone(&resume_holder),
            #[cfg(target_os = "linux")]
            arena_write_handler: Arc::clone(&arena_write_handler),
        });

        // The application reads the Data lane's bulk channel itself: what
        // it has not read is held against the sender's credit, with no
        // queue of this end's between them to fill.
        let bulk_data_rx = prepared.bulk_data_rx.take().expect("a prepared connection has its bulk channel");
        let recv_state = InboundReceiver::new(inbound_rx, bulk_data_rx, prepared.data_command_tx.clone());

        let cancel_token = tokio_util::sync::CancellationToken::new();
        let read_halt = prepared.read_halt.clone();

        // Phase 2: spawn lane tasks with the real router
        let runtime = connection::spawn_lanes(prepared, client_router);
        setup.stage("lanes spawned", now());
        setup.finish(0);
        let lane_cancel = runtime.lane_cancel.clone();
        let outcome = runtime.outcome.clone();

        // Phase transition task — sets ClientPhase::Closed when lanes exit
        let phase_shutdown = Arc::clone(&phase);
        let shutdown_lane_cancel = lane_cancel.clone();
        let child_cancel = cancel_token.child_token();
        let ended = tokio_util::sync::CancellationToken::new();
        let phase_ended = ended.clone();
        tokio::spawn(async move {
            tokio::select! {
                biased;
                () = child_cancel.cancelled() => {}
                () = shutdown_lane_cancel.cancelled() => {}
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
            outcome,
            guard: ClientGuard { cancel: cancel_token, read_halt },
            runtime: Some(runtime),
            content_holder,
            resume_holder,
            publisher,
            events: config.queues.events,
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

    /// Completes when the session has ended, whichever end ended it, with
    /// how it ended: [`Self::phase`] is terminal from then. At once for a
    /// session already over. An end the application asked for is as much
    /// an outcome as a failure (`SessionOutcome::Closed`).
    ///
    /// The reason is the one the session's lanes gave: the first of them
    /// to end for a reason of its own gives it, and the Control lane
    /// judges every other end. It is waited for, so it is never missed
    /// for having come a moment after the first lane ended. Only a
    /// session whose tasks were all stopped before any gave one (its
    /// runtime shut down under it) is `ConnectionLost` for want of a
    /// reason.
    pub async fn closed(&self) -> crate::v4::io::read_task::SessionOutcome {
        self.ended.cancelled().await;
        let mut outcome = self.outcome.clone();
        // Ends with the reason, or with every lane task gone.
        let given = outcome.wait_for(Option::is_some).await.ok().and_then(|reason| reason.clone());
        given.unwrap_or(crate::v4::io::read_task::SessionOutcome::ConnectionLost)
    }

    /// How the session ended, if it has and a lane has said how.
    #[must_use]
    pub fn close_reason(&self) -> Option<crate::v4::io::read_task::SessionOutcome> {
        self.outcome.borrow().clone()
    }

    #[cfg(target_os = "linux")]
    pub fn streaming_sender(&self) -> Option<&crate::v4::streaming::send::StreamingSender> {
        self.streaming_sender.as_ref()
    }

    /// Set a callback for inbound streaming arena writes. It is given
    /// each slot's content as the transport has it
    /// (`streaming::SlotData`): in the arena, uncopied, when the arena
    /// does not check integrity. The transport returns the slot to its
    /// writer when the callback returns. The callback runs on the Handoff
    /// lane's task: do not block. Call this before any ArenaWrite frame
    /// arrives (immediately after connect). If not set, each write is
    /// copied out and delivered by `recv` as `Inbound::ArenaWrite`.
    #[cfg(target_os = "linux")]
    pub fn set_arena_write_handler<F>(&self, handler: F)
    where
        F: Fn(&ConnectionInfo, &SharedMemRef, SlotData<'_>) + Send + Sync + 'static,
    {
        *self.arena_write_handler.lock() = Some(Arc::new(handler));
    }

    /// Send the peer the request `payload`, at the clearance `level`, and
    /// wait up to `ack_timeout` for its application to take it. `level`
    /// is what the peer's application is told the request was sent at
    /// (`router::Request::sender_clearance`): what it carries the request
    /// on at, when it asks another for the answer.
    ///
    /// # Errors
    ///
    /// `AboveClearance` for a level above the session's: nothing is sent.
    /// `Rejected` with the peer's reason; `AckTimeout`; `NotQueued`;
    /// `SessionEnded`.
    pub async fn send_request(&self, payload: &[u8], level: Clearance, ack_timeout: Duration) -> Result<SendDelivered, SendError> {
        self.send_state.send_request(payload, level, ack_timeout).await
    }

    /// Ask the peer `payload`, at the clearance `level`
    /// ([`Self::send_request`]), and wait up to `timeout` for its
    /// application's answer.
    ///
    /// # Errors
    ///
    /// `AboveClearance` for a level above the session's: nothing is sent.
    /// `Rejected` with the peer's reason; `Timeout`; `NotQueued`;
    /// `SessionEnded`.
    pub async fn request_reply(&self, payload: &[u8], level: Clearance, timeout: Duration) -> Result<ReplyPayload, RequestReplyError> {
        self.send_state.request_reply(payload, level, timeout).await
    }

    /// Tell the peer `payload`, at the clearance `level`
    /// ([`Self::send_request`]); no answer is awaited.
    ///
    /// # Errors
    ///
    /// `AboveClearance` for a level above the session's: nothing is sent.
    /// Otherwise as [`Self::send_raw_outbound`].
    pub async fn send_notify(&self, payload: &[u8], level: Clearance) -> Result<(), ClientError> {
        self.send_state.send_notify(payload, level).await
    }

    /// Send `payload` as the transfer `transfer_id` on `stream_id`. The
    /// payload is shared with the transport, not copied: a `Vec<u8>`
    /// converts into it without a copy.
    ///
    /// `transfer_id` is the caller's name for the transfer, unique among
    /// its transfers to this peer (`uuid::Uuid::now_v7()` makes one). It
    /// is what the caller continues the transfer by
    /// ([`Self::resume_bulk`]) when this returns without the receiver
    /// having all of it (cancelled, timed out, the connection lost) or
    /// never returns (its future dropped), and what it ends it by
    /// ([`Self::abandon_bulk`]).
    ///
    /// `deadline` bounds the whole of it: the dispatch, which goes no
    /// faster than the receiver's application reads
    /// (`stream::flow_control`), and the wait for the acknowledgement. It
    /// is the caller's own (a `Duration`), or the one the session gives a
    /// transfer of this size ([`TransferDeadline::ForItsSize`]). A
    /// transfer that outlasts it is cancelled (`DispatchTimeout`,
    /// `AckTimeout`), as is one whose `send_bulk` is dropped; where the
    /// session negotiated RESUME its receiver keeps what it has of it.
    pub async fn send_bulk(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: bytes::Bytes,
        deadline: impl Into<TransferDeadline>,
    ) -> Result<BulkDelivered, BulkError> {
        self.send_state.send_bulk(stream_id, transfer_id, payload, deadline.into()).await
    }

    /// Continue the transfer `transfer_id` of `payload`, interrupted
    /// before the receiver had all of it, on `stream_id` of this
    /// connection: the one it was begun on, or a later one to the same
    /// peer. The receiver says how much of the transfer it holds and only
    /// the rest is sent; `Ok` is the acknowledgement of the whole, its
    /// content proved against the digest announced at its start.
    ///
    /// `payload` is the content the transfer was begun with. `deadline`
    /// is as for [`Self::send_bulk`]; a transfer that outlasts it is
    /// suspended again and can be continued again.
    ///
    /// # Errors
    ///
    /// `ResumeRefused` with the receiver's reason when it does not
    /// continue the transfer: nothing was sent, and the transfer is sent
    /// anew ([`Self::send_bulk`]). Otherwise as `send_bulk`.
    pub async fn resume_bulk(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: bytes::Bytes,
        deadline: impl Into<TransferDeadline>,
    ) -> Result<BulkDelivered, BulkError> {
        self.send_state.resume_bulk(stream_id, transfer_id, payload, deadline.into()).await
    }

    /// End this end's transfer `transfer_id` for good, for `reason`
    /// (STREAM_RESET): awaited on `stream_id`, its send returns
    /// `Cancelled`; suspended at the receiver, it is kept there no longer
    /// and cannot be continued. Never waits.
    pub fn abandon_bulk(&self, stream_id: u8, transfer_id: uuid::Uuid, reason: FailureCode) {
        self.send_state.abandon_bulk(stream_id, transfer_id, reason);
    }

    /// Say which interrupted transfers this application still holds what
    /// it was given of, for the peer continuing one that an earlier
    /// connection of this application's suspended
    /// (`FrameRouter::on_bulk_resume`): `holds` is asked with the
    /// transfer's id and what was given of it, on the Data lane's task,
    /// and must not block. With none set every such resume is refused: a
    /// client's own receiver keeps what it assembled only as long as its
    /// connection. A transfer suspended on this connection is continued
    /// without asking.
    pub fn set_resume_holder<F>(&self, holds: F)
    where
        F: Fn(uuid::Uuid, crate::v4::stream::resume::Held) -> bool + Send + Sync + 'static,
    {
        *self.resume_holder.lock() = Some(Arc::new(holds));
    }
    /// Offer a transfer on `stream_id` by naming its content: `total_bytes`
    /// that both applications know by `content_hash`, an address of their
    /// own choosing. `Ok` when the receiving application holds it: the
    /// transfer is delivered with nothing sent.
    ///
    /// # Errors
    ///
    /// `PeerRejected` when the receiver does not hold the content (by
    /// convention `FailureCode::DedupCacheMiss`): send it with
    /// [`Self::send_bulk`]. Otherwise as `send_bulk`.
    pub async fn send_bulk_reference(
        &self,
        stream_id: u8,
        content_hash: [u8; 32],
        total_bytes: u64,
        ack_timeout: Duration,
    ) -> Result<BulkDelivered, BulkError> {
        self.send_state.send_bulk_reference(stream_id, content_hash, total_bytes, ack_timeout).await
    }

    /// Say which content this application holds, for the peer's offers of
    /// a transfer by reference (`FrameRouter::on_bulk_reference`): `holds`
    /// is asked with the content's address and size, on the Data lane's
    /// task, and must not block. With none set every offer is refused as
    /// not held.
    pub fn set_content_holder<F>(&self, holds: F)
    where
        F: Fn(&[u8; 32], u64) -> bool + Send + Sync + 'static,
    {
        *self.content_holder.lock() = Some(Arc::new(holds));
    }

    /// Tell the peer that the content `content_hash` names is withdrawn
    /// (CHANNEL_REVOKE): its application is told
    /// (`FrameRouter::on_content_revoked`) and takes no reference to it
    /// after.
    ///
    /// # Errors
    ///
    /// As [`Self::send_raw_outbound`].
    pub async fn revoke_content(&self, content_hash: [u8; 32]) -> Result<(), ClientError> {
        self.send_raw_outbound(OutboundFrame::revoke_content(content_hash)).await
    }

    /// Ask the peer to publish to this client its events on `topics`
    /// (CHANNEL_SUBSCRIBE), those that pass `conditions` (`conditions`;
    /// none admits every event), and wait up to `within` for its answer.
    /// The subscription's events come through what is returned.
    ///
    /// # Errors
    ///
    /// [`SubscribeError`]: `Refused` with the peer's reason when it did
    /// not register the subscription; the session is unaffected.
    pub async fn subscribe(
        &self,
        topics: &[crate::v4::topics::Topic],
        conditions: &[u8],
        within: Duration,
    ) -> Result<Subscription, SubscribeError> {
        let calls = &self.send_state.calls;
        if !self.phase().can_send() {
            return Err(SubscribeError::SessionEnded(calls.ended()));
        }
        subscribe::subscribe(&calls.subscribed, &self.send_state.outbound_tx, self.events, topics, conditions, within).await
    }

    /// Publish `payload` on `topic`, at the clearance `level`, to the
    /// peer, if the session agreed that clearance and a subscription of
    /// the peer's wants it (`topics::Publisher::publish`). Never waits.
    ///
    /// # Errors
    ///
    /// As [`crate::v4::topics::Publisher::publish`].
    pub fn publish(
        &self,
        topic: &crate::v4::topics::Topic,
        level: Clearance,
        payload: &[u8],
    ) -> Result<crate::v4::topics::Published, crate::v4::topics::PublishError> {
        self.publisher.publish(topic, level, payload)
    }

    /// Ask the peer to state its outbound audit chain now (AUDIT_QUERY):
    /// its answer is compared with this end's inbound chain as every
    /// checkpoint is (`BulkCounters::audit_checkpoints_verified` counts
    /// the comparison; a difference ends the session).
    ///
    /// # Errors
    ///
    /// As [`Self::send_raw_outbound`].
    pub async fn request_audit_checkpoint(&self) -> Result<(), ClientError> {
        self.send_raw_outbound(OutboundFrame::audit_query()).await
    }

    /// Rotate the session's keys: resolves once both ends use the next
    /// epoch's. The peer's answer is due within the transport's own
    /// deadline, after which the session ends.
    ///
    /// # Errors
    ///
    /// `SessionEnded`, with how it ended, when the session has ended or
    /// ends first; `Refused` with why the rotation did not start or
    /// complete.
    pub async fn rotate_keys(&self) -> Result<(), RotateError> {
        self.send_state.rotate_keys().await
    }
    /// Cancel this end's transfer on `stream_id`
    /// (`send::SendState::cancel_bulk`).
    pub fn cancel_bulk(&self, stream_id: u8) {
        self.send_state.cancel_bulk(stream_id);
    }
    pub async fn recv(&self) -> Option<Inbound> { self.recv_state.recv().await }
    pub async fn recv_bulk_chunk(&self) -> Option<BulkChunk> { self.recv_state.recv_bulk_chunk().await }
    pub async fn recv_bulk(&self) -> Option<(u8, Result<Vec<u8>, BulkError>)> { self.recv_state.recv_bulk().await }
    /// Abandon the peer's inbound transfer on `stream_id`; see
    /// [`recv::InboundReceiver::abandon_inbound`].
    ///
    /// # Errors
    ///
    /// `ConnectionClosed` when the connection's lanes have ended.
    pub async fn abandon_inbound(&self, stream_id: u8) -> Result<(), crate::v4::io::control_loop::lane::data::ConnectionClosed> {
        self.recv_state.abandon_inbound(stream_id).await
    }

    /// Forget the peer's suspended transfer `transfer_id`; see
    /// [`recv::InboundReceiver::forget_suspended`].
    ///
    /// # Errors
    ///
    /// `ConnectionClosed` when the connection's lanes have ended.
    pub async fn forget_suspended(&self, transfer_id: uuid::Uuid) -> Result<(), crate::v4::io::control_loop::lane::data::ConnectionClosed> {
        self.recv_state.forget_suspended(transfer_id).await
    }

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
                () = lc.cancelled() => {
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
