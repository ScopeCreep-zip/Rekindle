//! Two-phase connection setup — shared infrastructure between server and client.
//!
//! Phase 1: `prepare_connection(params)` — creates channels, per-lane state,
//! shared state, BulkSender, BulkReceiver, uring threads. Returns
//! `ConnectionPrepared` with outbound_tx and bulk_sender for the caller
//! to construct a router.
//!
//! Phase 2: `spawn_lanes(prepared, router)` — spawns 4 lane tasks + 1 audit
//! merge + 1 bulk data bridge. Returns `ConnectionRuntime` for lifetime
//! management.
//!
//! The two-phase design breaks the circular dependency: the router needs
//! outbound_tx (created in phase 1), and the lane tasks need the router
//! (provided in phase 2).

use std::future::Future;
use std::sync::Arc;

use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::v4::audit::chain::{AuditChain, AuditKey};
use crate::v4::bulk::counters::BulkCounters;
use crate::v4::bulk::send::BulkSender;
use crate::v4::client::send::{Calls, SendState};
use crate::v4::client::ClientPhase;
use crate::v4::config::SessionConfig;
use crate::v4::handlers::stream::transfer::Bodies;
use crate::v4::router::Answers;
use crate::v4::crypto::keys::{DerivedKeys, EpochSecret};
use crate::v4::codec::aead::AeadAlgorithm;
use crate::v4::handlers::channel::rotate::KeyRotation;
use crate::v4::io::control_loop::audit_merge::{AuditMerge, ChainInput};
use crate::v4::io::control_loop::lane::data::DataCommand;
use crate::v4::io::control_loop::lane::state::{
    AuditState, ControlState, DataState, HandoffState,
};
use crate::v4::io::control_loop::lane::FrameLoop;
use crate::v4::io::control_loop::shared_state::{SessionStateHandle, SharedAuditLinks, SharedSessionState};
use crate::v4::io::control_loop::{self, BulkDataSignal, WriteError};
use crate::v4::io::encode::FrameEncoder;
use crate::v4::io::epoch_gate::epoch_gate;
use crate::v4::io::lane_channels::LaneChannels;
use crate::v4::io::progress::IoProgress;
use crate::v4::io::read_task::{InboundPath, ReadHalt};
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::session::SessionRole;
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;
use crate::v4::bulk::Class;
use crate::v4::wire::outbound::{ControlCommand, OutboundReceiver, OutboundSender};

#[cfg(target_os = "linux")]
use crate::v4::streaming::send::OfferedArena;
#[cfg(target_os = "linux")]
use crate::v4::streaming::sidechannel::SideChannel;

// ── Connection parameters ───────────────────────────────────────

pub struct ConnectionParams {
    pub owned_fd: Arc<std::os::unix::net::UnixStream>,
    pub encoder: Arc<FrameEncoder>,
    pub decoder: crate::v4::io::decode::FrameDecoder,
    /// The first key epoch's secret (`HandshakeResult::secret`).
    pub secret: EpochSecret,
    /// The first epoch's keys (`HandshakeResult::keys`).
    pub keys: DerivedKeys,
    pub handshake_hash: [u8; 32],
    pub role: SessionRole,
    pub agreed_aead: AeadAlgorithm,
    pub session_id: uuid::Uuid,
    pub conn_id: u64,
    pub local_peer_id: [u8; 32],
    pub remote_peer_id: [u8; 32],
    /// The name the admission policy admitted the remote peer under.
    pub principal: Option<Arc<str>>,
    /// The remote peer's kernel credentials, latched at connect.
    pub peer_credentials: crate::v4::socket::PeerCredentials,
    pub agreed_clearance: Clearance,
    pub active_capabilities: CapabilityBits,
    /// The class of traffic the session carries
    /// (`HandshakeResult::class`): its turn for the bulk buffers and
    /// workers.
    pub class: Class,
    /// The session's configuration: the bulk workers and buffers it runs
    /// on (`SessionConfig::bulk`) and what it counts into
    /// (`SessionConfig::counters`) among it.
    pub config: SessionConfig,
    pub thread_name_prefix: String,
}

impl ConnectionParams {
    /// What a session runs on, from the handshake that agreed it: the one
    /// place a handshake's result becomes a connection's parameters, for a
    /// dialler and a listener alike. `stream` is the socket the handshake
    /// ran on; `conn_id` and `thread_name_prefix` are the caller's names
    /// for the connection and its I/O threads.
    ///
    /// The quota slots the admission took (a listener's; a dialler's are
    /// none) are handed back: they are held for the session's life by
    /// whoever runs it, and released when dropped.
    #[must_use]
    pub fn of(
        stream: Arc<std::os::unix::net::UnixStream>,
        handshake: crate::v4::session::handshake::HandshakeResult,
        role: SessionRole,
        conn_id: u64,
        peer_credentials: crate::v4::socket::PeerCredentials,
        config: SessionConfig,
        thread_name_prefix: &str,
    ) -> (Self, crate::v4::session::admission::Holds) {
        let crate::v4::session::handshake::HandshakeResult {
            session_id, local_peer_id, remote_peer_id, principal, holds,
            active_capabilities, agreed_clearance, agreed_aead, class,
            handshake_hash, secret, keys, encoder, decoder,
        } = handshake;
        let params = Self {
            owned_fd: stream,
            encoder: Arc::new(encoder),
            decoder, secret, keys, handshake_hash, role, agreed_aead,
            session_id, conn_id, local_peer_id, remote_peer_id, principal,
            peer_credentials, agreed_clearance, active_capabilities, class, config,
            thread_name_prefix: thread_name_prefix.to_owned(),
        };
        (params, holds)
    }
}

/// What a connection starts with of shared-memory streaming; the default
/// is none of it, which is all a target without it can hold.
#[derive(Default)]
pub struct ArenaBootstrap {
    /// The arenas this end writes, in arena id order.
    #[cfg(target_os = "linux")]
    pub offered: Vec<OfferedArena>,
    /// The fds of the peer's arena, already received, for its ArenaSetup.
    #[cfg(target_os = "linux")]
    pub pending_fds: Option<(std::os::unix::io::OwnedFd, std::os::unix::io::OwnedFd)>,
    #[cfg(target_os = "linux")]
    pub sidechannel: Option<Arc<SideChannel>>,
}

/// Room for the write task's failures. It reports one: a write error is
/// fatal to the stream, and the task ends at its first.
const WRITE_ERRORS: usize = 1;

// ── Phase 1 output ──────────────────────────────────────────────

pub struct ConnectionPrepared {
    /// What this end sends with, and the calls it awaits answers to
    /// (`client::send`): the one of its session, for a dialler's client
    /// and a listener's handle alike. Its `calls` are what the session's
    /// router settles from.
    pub(crate) send: Arc<SendState>,
    pub outbound_tx: OutboundSender,
    pub command_tx: mpsc::Sender<ControlCommand>,
    pub bulk_sender: BulkSender,
    /// Publishes this end's events to the peer, where it subscribed to
    /// their topics (`topics`).
    pub publisher: crate::v4::topics::Publisher,
    /// The Data lane's commands, for the application to abandon an inbound
    /// transfer or forget a suspended one (`DataCommand`).
    pub data_command_tx: mpsc::Sender<DataCommand>,
    pub read_halt: ReadHalt,
    pub read_handle: std::thread::JoinHandle<()>,
    pub write_handle: std::thread::JoinHandle<()>,
    pub owned_fd: Arc<std::os::unix::net::UnixStream>,
    pub conn_id: u64,
    pub session_id: uuid::Uuid,
    pub remote_peer_id: [u8; 32],
    pub agreed_clearance: Clearance,
    pub active_capabilities: CapabilityBits,
    // Internal — consumed by spawn_lanes
    outbound_rx: OutboundReceiver,
    command_rx: mpsc::Receiver<ControlCommand>,
    write_error_rx: mpsc::Receiver<WriteError>,
    data_command_rx: mpsc::Receiver<DataCommand>,
    audit_merge_tx: mpsc::Sender<ChainInput>,
    audit_merge_rx: mpsc::Receiver<ChainInput>,
    lane_channels: LaneChannels,
    inbound_lane_receivers: control_loop::LaneInboundReceivers,
    encoder: Arc<FrameEncoder>,
    counters: Arc<BulkCounters>,
    shared: SessionStateHandle,
    /// The audit chains' published positions, for a handle on the
    /// connection to state them.
    pub audit_links: Arc<SharedAuditLinks>,
    pub connection_info: ConnectionInfo,
    progress: IoProgress,
    outbound_chain: AuditChain,
    inbound_chain: AuditChain,
    sent_chunk_queue: crate::v4::bulk::SentChunkQueue,
    sent_chunk_wake: rekindle_transport_buff::adapters::tokio::TokioWake,
    recv_result_queue: Arc<rekindle_transport_buff::DispatchQueue<
        crate::v4::bulk::recv::BulkDecryptResult,
        rekindle_transport_buff::adapters::tokio::TokioWake,
    >>,
    /// The application's end of the bulk channel: what the Data lane
    /// delivers of inbound transfers (`BulkDataSignal`).
    pub bulk_data_rx: Option<mpsc::UnboundedReceiver<BulkDataSignal>>,
    control_state: ControlState,
    data_state: DataState,
    handoff_state: HandoffState,
    audit_state: AuditState,
    config: Arc<SessionConfig>,
    decrypt_pipeline: crate::v4::bulk::recv::Pipeline,
}

// ── Phase 2 output ──────────────────────────────────────────────

pub struct ConnectionRuntime {
    pub outbound_tx: OutboundSender,
    pub command_tx: mpsc::Sender<ControlCommand>,
    pub bulk_sender: BulkSender,
    /// Cancelled when the first lane task returns: the session is ending.
    pub lane_cancel: CancellationToken,
    /// How the session ended, once the Control lane has judged it.
    pub outcome: tokio::sync::watch::Receiver<Option<crate::v4::io::read_task::SessionOutcome>>,
    /// The lane tasks and the audit merge. Dropping the runtime aborts
    /// them; [`shutdown_connection`] awaits them.
    lanes: JoinSet<()>,
    pub read_halt: ReadHalt,
    pub read_handle: std::thread::JoinHandle<()>,
    pub write_handle: std::thread::JoinHandle<()>,
    pub owned_fd: Arc<std::os::unix::net::UnixStream>,
    /// How long the lanes have to flush when the connection is shut down
    /// (`Deadlines::flush`).
    flush: std::time::Duration,
}

// ── Phase 1: prepare ────────────────────────────────────────────

pub fn prepare_connection(
    params: ConnectionParams,
    arena: ArenaBootstrap,
) -> ConnectionPrepared {
    let config = Arc::new(params.config);
    let bulk = Arc::clone(&config.bulk);
    let queues = config.queues;

    // The read task's wake: raised by whatever it may be waiting for (a
    // lane taking a frame, a buffer or a pipeline place freed, a
    // rotation's answer), each of which is given it below.
    let read_wake = crate::v4::io::wake::ReadWake::new().expect("a connection has two descriptors for its read task's wake");

    // Channels
    // The bulk channel holds every send buffer the process has: a chunk
    // on it is in one, so the workers, which cannot wait, never find it
    // full.
    let (lane_channels, bulk_wire_tx, lane_receivers) =
        LaneChannels::new(queues.sealed, bulk.send.stats().shape.count, config.deadlines.send_stall);
    let (inbound_lane_senders, inbound_lane_receivers) =
        control_loop::create_lane_inbound_channels(&read_wake, queues.opened);
    let (write_error_tx, write_error_rx) = mpsc::channel::<WriteError>(WRITE_ERRORS);
    let (outbound_tx, outbound_rx) = OutboundSender::queue(queues.outbound_bytes, queues.outbound_reserve_bytes);
    let (command_tx, command_rx) = mpsc::channel::<ControlCommand>(queues.commands);
    let (sent_chunk_queue, sent_chunk_wake) =
        crate::v4::bulk::new_sent_chunk_queue(queues.sealed_chunks(bulk.workers.threads()));
    // Without a depth: what it holds is bounded by what its signals carry
    // (`BulkDataSignal`), and the Data lane never waits on it.
    let (bulk_data_tx, bulk_data_rx) = mpsc::unbounded_channel::<BulkDataSignal>();
    let (audit_merge_tx, audit_merge_rx) = mpsc::channel::<ChainInput>(queues.links());
    let (data_command_tx, data_command_rx) = mpsc::channel::<DataCommand>(queues.data_commands);

    // BulkSender
    let bulk_sender = BulkSender::new(
        Arc::clone(&params.encoder),
        bulk.workers.clone(),
        bulk_wire_tx,
        Arc::clone(&sent_chunk_queue),
        command_tx.clone(),
        bulk.send.clone(),
        params.class,
    );

    // The bulk receiver holds no keys: its workers open under the frame
    // decoder's.
    let recv_result_wake = rekindle_transport_buff::adapters::tokio::TokioWake::new();
    let recv_result_queue = Arc::new(
        rekindle_transport_buff::DispatchQueue::new(crate::v4::bulk::recv::MAX_IN_FLIGHT, recv_result_wake.clone()),
    );
    let bulk_receiver = crate::v4::bulk::recv::BulkReceiver::new(
        bulk.workers.clone(),
        Arc::clone(&recv_result_queue),
        bulk.recv.clone(),
        params.class,
        config.max_pending_bytes_per_session,
        Arc::clone(&read_wake),
    );
    let decrypt_pipeline = bulk_receiver.pipeline();
    let bulk_threshold = config.bulk_decrypt_threshold;

    // Shared state
    let shared: SessionStateHandle = Arc::new(parking_lot::RwLock::new(SharedSessionState {
        session_state: crate::v4::session::state::SessionState::Established,
    }));

    let chain = |direction: crate::v4::crypto::keys::DirectionKeys| {
        AuditChain::new(AuditKey::new(&direction.audit), params.handshake_hash)
    };
    let outbound_chain = chain(params.keys.outbound(params.role));
    let inbound_chain = chain(params.keys.inbound(params.role));
    let audit_links = Arc::new(SharedAuditLinks::new(params.handshake_hash));

    let connection_info = ConnectionInfo {
        conn_id: params.conn_id, session_id: params.session_id,
        peer_id: params.remote_peer_id, principal: params.principal.clone(),
        peer_credentials: params.peer_credentials,
        clearance: params.agreed_clearance,
        capabilities: params.active_capabilities,
    };

    let (epoch_installer, epoch_gate) = epoch_gate(Arc::clone(&read_wake));
    // Written by the read and write tasks, read by the Control lane's
    // heartbeat.
    let progress = IoProgress::new(crate::v4::clock::now());
    let read_halt = ReadHalt::new(Arc::clone(&params.owned_fd));

    // The peer's subscriptions to this end's events: the Control lane
    // registers them, the publisher reads them.
    let peer_interest = crate::v4::handlers::channel::subscribe::PeerInterest::new(config.max_subscriptions);
    let publisher = crate::v4::topics::Publisher::new(
        peer_interest.clone(),
        outbound_tx.clone(),
        params.agreed_clearance,
        params.local_peer_id,
    );

    // What this end sends with, for either role: its calls to the peer
    // and the record their answers are settled from. Made once, here; a
    // dialler's client and a listener's handle are both given it, and so
    // is the Control lane, for the answers this end owes.
    let send = Arc::new(SendState {
        outbound_tx: outbound_tx.clone(),
        command_tx: command_tx.clone(),
        bulk_sender: bulk_sender.clone(),
        calls: Calls::new(Arc::new(parking_lot::Mutex::new(ClientPhase::Ready)), config.max_pending_requests),
        agreed_clearance: params.agreed_clearance,
        drain: config.deadlines.drain,
        transfer: config.deadlines.transfer,
    });
    // The message bodies the peer sends ahead of the datagrams that name
    // them: the Data lane holds them, the Control lane takes them.
    let bodies = Bodies::default();

    // Per-lane state, each from its one constructor (`lane::state`).
    let control_state = ControlState::new(
        KeyRotation::new(
            params.secret,
            params.role,
            params.agreed_aead,
            Arc::clone(&shared),
            audit_merge_tx.clone(),
            epoch_installer,
            config.deadlines.rotation_commit,
        ),
        peer_interest,
        Answers::of(Arc::clone(&send)),
        bodies.clone(),
        Arc::clone(&audit_links),
        audit_merge_tx.clone(),
        params.agreed_clearance,
        Arc::clone(&config),
    );

    let data_state = DataState::new(
        bulk_sender.granter(),
        bulk_data_tx,
        Arc::clone(&audit_links),
        audit_merge_tx.clone(),
        // Whose transfers this session keeps when they are interrupted,
        // and continues: the peer Noise authenticated.
        crate::v4::stream::resume::Session {
            peer: params.remote_peer_id,
            id: params.session_id,
            clearance: params.agreed_clearance,
        },
        params.active_capabilities,
        Arc::clone(&config),
        bodies,
    );

    #[cfg(target_os = "linux")]
    let handoff_state = HandoffState {
        offered: arena.offered,
        imported: Vec::new(),
        proved: Vec::new(),
        sidechannel: arena.sidechannel,
        pending_arena_fds: arena.pending_fds,
        conn_id: params.conn_id,
    };
    #[cfg(not(target_os = "linux"))]
    let handoff_state = {
        let ArenaBootstrap {} = arena;
        HandoffState { conn_id: params.conn_id }
    };

    let audit_state = AuditState { chains: audit_merge_tx.clone() };

    // The read and write tasks, each on its own OS thread.
    let conn_id = params.conn_id;
    let inbound = InboundPath::new(
        params.decoder, bulk_receiver, bulk_threshold,
        Arc::clone(&config.counters),
        progress.clone(),
        epoch_gate, inbound_lane_senders, read_wake,
    );
    let (read_handle, write_handle) = spawn_io(
        &params.owned_fd, &params.thread_name_prefix, conn_id,
        inbound, read_halt.clone(),
        lane_receivers, Arc::clone(&config.counters), progress.clone(), write_error_tx,
    );

    ConnectionPrepared {
        send,
        bulk_data_rx: Some(bulk_data_rx),
        outbound_tx: outbound_tx.clone(),
        command_tx: command_tx.clone(),
        bulk_sender,
        publisher,
        data_command_tx,
        read_halt,
        read_handle, write_handle,
        owned_fd: params.owned_fd,
        conn_id: params.conn_id,
        session_id: params.session_id,
        remote_peer_id: params.remote_peer_id,
        agreed_clearance: params.agreed_clearance,
        active_capabilities: params.active_capabilities,
        outbound_rx, command_rx, write_error_rx,
        data_command_rx,
        audit_merge_tx, audit_merge_rx,
        lane_channels, inbound_lane_receivers,
        encoder: params.encoder,
        counters: Arc::clone(&config.counters),
        shared, audit_links, connection_info,
        progress,
        outbound_chain, inbound_chain,
        sent_chunk_queue, sent_chunk_wake,
        recv_result_queue,
        control_state, data_state, handoff_state, audit_state,
        config, decrypt_pipeline,
    }
}

/// Spawn the connection's read and write tasks, each on its own OS thread,
/// on the I/O the process runs on (`io::backend`): io_uring where the
/// kernel admits a ring, blocking reads and writes otherwise. Each thread
/// holds the socket until it exits.
fn spawn_io(
    stream: &Arc<std::os::unix::net::UnixStream>,
    thread_name_prefix: &str,
    conn_id: u64,
    inbound: InboundPath,
    read_halt: ReadHalt,
    lanes: crate::v4::io::lane_channels::LaneReceivers,
    counters: Arc<BulkCounters>,
    progress: IoProgress,
    write_error_tx: mpsc::Sender<WriteError>,
) -> (std::thread::JoinHandle<()>, std::thread::JoinHandle<()>) {
    use crate::v4::io::backend::{backend, IoBackend};

    type Task = Box<dyn FnOnce() + Send + 'static>;
    let write_stream = Arc::clone(stream);
    let read_stream = Arc::clone(stream);

    let (write, read): (Task, Task) = match backend() {
        #[cfg(target_os = "linux")]
        IoBackend::Ring => {
            use std::os::unix::io::AsRawFd;
            let fd = stream.as_raw_fd();
            (
                Box::new(move || {
                    crate::v4::io::uring_write_task::run(fd, lanes, counters, progress, write_error_tx);
                    drop(write_stream);
                }),
                Box::new(move || {
                    crate::v4::io::uring_read_task::run(fd, inbound, read_halt);
                    drop(read_stream);
                }),
            )
        }
        IoBackend::Blocking(_) => {
            // Both tasks block on the socket: a full kernel buffer blocks a
            // write, and an empty one a read, instead of failing them. The
            // mode is read and, when it is not blocking, written with
            // fcntl, which the transport states (`v4::syscalls`), as
            // systemd's `fd_nonblock` and mio do; std's `set_nonblocking`
            // writes it with an ioctl on Linux, which it does not state.
            use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
            let flags = fcntl_getfl(&**stream).expect("connection socket's flags are read");
            if flags.contains(OFlags::NONBLOCK) {
                fcntl_setfl(&**stream, flags.difference(OFlags::NONBLOCK)).expect("connection socket set to blocking mode");
            }
            (
                Box::new(move || crate::v4::io::write_task::run(write_stream, lanes, counters, progress, write_error_tx)),
                Box::new(move || crate::v4::io::read_task::run(read_stream, inbound, read_halt)),
            )
        }
    };

    let write_handle = std::thread::Builder::new()
        .name(format!("{thread_name_prefix}-write-{conn_id}"))
        .spawn(write)
        .expect("failed to spawn the write task");
    let read_handle = std::thread::Builder::new()
        .name(format!("{thread_name_prefix}-read-{conn_id}"))
        .spawn(read)
        .expect("failed to spawn the read task");
    (read_handle, write_handle)
}

// ── Phase 2: spawn lanes ────────────────────────────────────────

pub fn spawn_lanes(
    prepared: ConnectionPrepared,
    router: Arc<dyn FrameRouter>,
) -> ConnectionRuntime {
    let lane_cancel = CancellationToken::new();

    // Destructure prepared — each field is moved exactly once.
    // This prevents use-after-move when spawning multiple async tasks.
    let ConnectionPrepared {
        send: _,
        outbound_tx, command_tx, bulk_sender, publisher: _, data_command_tx: _,
        read_halt, read_handle, write_handle, owned_fd,
        conn_id: _, session_id: _, remote_peer_id: _,
        agreed_clearance: _, active_capabilities: _,
        outbound_rx, command_rx, write_error_rx,
        data_command_rx,
        audit_merge_tx, audit_merge_rx,
        lane_channels, inbound_lane_receivers,
        encoder, counters, shared, audit_links,
        connection_info, progress,
        outbound_chain, inbound_chain,
        sent_chunk_queue, sent_chunk_wake,
        recv_result_queue, bulk_data_rx: _,
        control_state, data_state, handoff_state, audit_state,
        config, decrypt_pipeline,
    } = prepared;

    let control_loop::LaneInboundReceivers {
        control_rx, data_rx, audit_rx, handoff_rx, read_ended,
    } = inbound_lane_receivers;

    let make_frame_loop = || {
        FrameLoop::new(Arc::clone(&shared), audit_merge_tx.clone(), lane_channels.clone(), Arc::clone(&encoder), Arc::clone(&counters))
    };

    let mut lanes = JoinSet::new();
    use crate::v4::io::control_loop::lane;

    // Why the session ended: the first reason any lane gives. A lane
    // other than Control that ends for a reason of its own gives it
    // here, the Control lane ends the session with it, and gives it
    // again as its own outcome; a session the Control lane ends gives
    // only that.
    let (outcome_tx, outcome) = tokio::sync::watch::channel(None);
    let ends = Ends { first: Arc::new(outcome_tx), any: lane_cancel.clone() };

    ends.spawn(
        &mut lanes,
        lane::handoff::run(handoff_rx, handoff_state, make_frame_loop(), Arc::clone(&router), connection_info.clone()),
    );
    ends.spawn(&mut lanes, lane::audit::run(audit_rx, audit_state, make_frame_loop()));
    ends.spawn(
        &mut lanes,
        lane::data::run(
            data_rx, data_state, make_frame_loop(), Arc::clone(&router), connection_info.clone(),
            recv_result_queue, decrypt_pipeline.clone(), sent_chunk_queue, sent_chunk_wake,
            data_command_rx,
        ),
    );
    let control = lane::control::run(
        control_rx, control_state, make_frame_loop(), router, connection_info,
        write_error_rx, outbound_rx, command_rx, Arc::clone(&counters), progress, outcome.clone(), read_ended,
    );
    ends.spawn(&mut lanes, async move {
        let outcome = control.await;
        tracing::debug!(?outcome, "control lane ended");
        Some(outcome)
    });

    let merge = AuditMerge::new(
        audit_merge_rx, outbound_chain, inbound_chain,
        config.deadlines.reorder_stall, config.checkpoint_config,
        shared, lane_channels, encoder, audit_links, decrypt_pipeline, bulk_sender.pipeline(), counters,
    );
    ends.spawn(&mut lanes, merge.run());

    ConnectionRuntime {
        outbound_tx, command_tx, bulk_sender,
        lane_cancel, outcome, lanes, read_halt,
        read_handle, write_handle, owned_fd,
        flush: config.deadlines.flush,
    }
}

/// How a connection's lane tasks tell of their ends.
struct Ends {
    /// Why the session ended: the first reason a lane gives, never
    /// replaced. Held only by the lane tasks, so that once they have all
    /// gone, whoever waits on it finds no reason is coming.
    first: Arc<tokio::sync::watch::Sender<control_loop::lane::LaneEnd>>,
    /// Cancelled when any lane task returns.
    any: CancellationToken,
}

impl Ends {
    /// Run `lane` as one of the connection's tasks. When it returns, its
    /// reason, if it has one and no lane gave one before it, becomes the
    /// session's; then the lane is seen to have ended, so whoever is
    /// woken by that finds the reason already there.
    fn spawn(&self, lanes: &mut JoinSet<()>, lane: impl Future<Output = control_loop::lane::LaneEnd> + Send + 'static) {
        let (first, any) = (Arc::clone(&self.first), self.any.clone());
        lanes.spawn(async move {
            if let Some(reason) = lane.await {
                first.send_if_modified(|given| {
                    let is_first = given.is_none();
                    if is_first {
                        *given = Some(reason);
                    }
                    is_first
                });
            }
            any.cancel();
        });
    }
}

/// End a connection: stop the read task, wait for every lane task to
/// return, join both I/O threads, close the socket.
///
/// The order is the dependency: the read task ends by handing its outcome
/// to the Control lane, each lane returns once the read task has ended, and
/// the write task ends once every lane has dropped its sender. The lanes
/// are awaited here, so they run while this waits; the threads are joined
/// off the async executor.
///
/// A peer that no longer reads leaves the write task in a send that never
/// completes, and lanes waiting on it. After the session's flush deadline
/// (`Deadlines::flush`) the socket is shut both ways: the send fails, the
/// write task ends, and the lanes with it.
pub async fn shutdown_connection(runtime: ConnectionRuntime) {
    let ConnectionRuntime { mut lanes, read_halt, read_handle, write_handle, owned_fd, flush, .. } = runtime;
    read_halt.halt();
    let mut flush = std::pin::pin!(tokio::time::sleep(flush));
    let mut shut = false;
    loop {
        tokio::select! {
            joined = lanes.join_next() => match joined {
                Some(Ok(())) => {}
                Some(Err(error)) => tracing::error!(%error, "lane task did not return"),
                None => break,
            },
            () = &mut flush, if !shut => {
                shut = true;
                tracing::warn!("connection not flushed within the grace: shutting the socket");
                if let Err(error) = owned_fd.shutdown(std::net::Shutdown::Both) {
                    tracing::debug!(%error, "socket shutdown failed");
                }
            }
        }
    }
    let io = tokio::task::spawn_blocking(move || [("read", read_handle.join()), ("write", write_handle.join())]);
    match io.await {
        Ok(joined) => {
            for (task, _) in joined.iter().filter(|(_, result)| result.is_err()) {
                tracing::error!(task, "I/O task thread ended by panic");
            }
        }
        Err(error) => tracing::error!(%error, "I/O threads not joined"),
    }
    drop(owned_fd);
}
