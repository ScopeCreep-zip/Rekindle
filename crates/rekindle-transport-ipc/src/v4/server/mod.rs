//! IPC bus server — accepts connections, authenticates via UCred + Noise IK,
//! spawns per-connection lane tasks via `io::connection`, and delivers
//! frames to the application through the FrameRouter trait.
//!
//! Binding refuses a path holding anything but a socket and a socket a live
//! listener answers on; only a stale socket (its connect refused) is
//! replaced. A parent directory the server creates is created `0700`; an
//! existing one is left as it is. The socket is `0600`, and the bind fails,
//! removing it, when that mode cannot be set. On drop the server removes the
//! socket only while the path is still the socket it bound.
//!
//! The accept loop does no handshake work: it takes a connection permit
//! (`SessionConfig::max_connections`), reads the dialler's credentials,
//! takes a slot of the dialler's user (`max_connections_per_uid`) or
//! refuses the connection, and hands the connection to a task of its own.
//! That task runs the handshake, under the admission policy, and the
//! session; the permit, the user's slot and the admission's quota slots are
//! released when it ends. A dialler stalling its handshake holds one permit
//! and one slot of its own user, never the accept loop.
//!
//! [`IpcServer::run`] ends when the server's cancel token is cancelled: it
//! then ends every session and handshake in progress, joins every
//! connection task, and reports any task that panicked.
//!
//! Every decision is passed to `ServerConfig::audit` when one is set: a
//! refusal at accept of credentials the kernel did not report or the
//! prologue cannot bind, a per-user refusal at accept, an admission
//! policy's refusal, a handshake
//! failure, an admission, a session superseded by a newer one of the
//! same peer (`session::admission::AtQuota::Supersede`), and the end of
//! every admitted session. A refusal is recorded before the dialler's
//! stream is closed; a session's end after what it held is released.

pub mod handle;
pub mod arena;

pub use handle::ConnectionHandle;

use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::v4::bulk::counters::BulkCounters;
use crate::v4::config::{SessionConfig, ServerConfig};
use crate::v4::io::connection::{self, ConnectionParams};
use crate::v4::router::FrameRouter;
use crate::v4::session::admission::{
    AdmissionAudit, AdmissionEvent, Decision, Observed, PeerAdmission, PeerPair, Slot, SlotKey,
    Tally,
};
use crate::v4::session::handshake::{bind_credentials, listener_handshake, HandshakeConfig};
use crate::v4::session::SessionRole;
use crate::v4::socket::{self, PeerCredentials};
use crate::v4::wire::failure::FailureCode;

/// Why an accept failed, by what ends the failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AcceptFailure {
    /// The connection being accepted was gone: nothing of the server's
    /// is wanting, and the next connection is accepted at once.
    Connection,
    /// The process or the system has no descriptor or memory for another
    /// connection (or the failure is none this server knows): it lasts
    /// until one is released.
    Resources,
}

impl AcceptFailure {
    fn of(error: &std::io::Error) -> Self {
        use std::io::ErrorKind;
        match error.kind() {
            ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset | ErrorKind::ConnectionRefused | ErrorKind::Interrupted => {
                Self::Connection
            }
            _ => Self::Resources,
        }
    }
}

/// What every connection task shares.
struct Shared<F> {
    router_factory: F,
    config: SessionConfig,
    /// How long after an accept failed for want of a resource the next is
    /// tried, when no connection of this server ends sooner.
    accept_retry: Duration,
    handshake_config: HandshakeConfig,
    admission: Arc<dyn PeerAdmission>,
    audit: Option<Arc<dyn AdmissionAudit>>,
    keypair: snow::Keypair,
    local_creds: PeerCredentials,
}

impl<F> Shared<F> {
    /// Pass one decision to the configured audit, if any.
    fn record(
        &self,
        conn_id: u64,
        peer_credentials: Option<PeerCredentials>,
        peer_id: Option<[u8; 32]>,
        decision: Decision,
    ) {
        if let Some(audit) = &self.audit {
            audit.record(&AdmissionEvent {
                conn_id,
                at: crate::v4::clock::wall_now().into(),
                peer_credentials,
                peer_id,
                decision,
            });
        }
    }
}

/// The IPC bus server.
pub struct IpcServer<F, R>
where
    F: Fn(ConnectionHandle) -> R + Send + Sync + 'static,
    R: FrameRouter,
{
    listener: UnixListener,
    socket_path: PathBuf,
    /// Device and inode of the socket this server bound: the path is
    /// removed on drop only while it still names this socket.
    socket_identity: (u64, u64),
    shared: Arc<Shared<F>>,
    next_conn_id: AtomicU64,
    conn_semaphore: Arc<Semaphore>,
    /// Connections accepted and not yet ended, handshakes included.
    live: Arc<AtomicUsize>,
    uid_tally: Arc<Tally>,
    cancel_token: CancellationToken,
    _marker: std::marker::PhantomData<R>,
}

#[derive(Debug)]
pub enum ServerError {
    Bind { path: String, source: std::io::Error },
    /// The socket path names something other than a socket; it is left as
    /// it is.
    NotASocket { path: String },
    /// A listener answers on the socket path; it is left as it is.
    AlreadyActive { path: String },
    Accept(std::io::Error),
    /// Connection tasks panicked, during the run or while it ended.
    ConnectionTasks { failures: Vec<String> },
}

impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bind { path, source } => write!(f, "cannot bind {path}: {source}"),
            Self::NotASocket { path } => write!(f, "{path} exists and is not a socket"),
            Self::AlreadyActive { path } => write!(f, "a listener is active on {path}"),
            Self::Accept(error) => write!(f, "accept failed: {error}"),
            Self::ConnectionTasks { failures } => {
                write!(f, "connection tasks failed: {}", failures.join("; "))
            }
        }
    }
}

impl std::error::Error for ServerError {}

/// What the accept loop hands a connection's task: the connection and the
/// capacity it holds until its session ends.
struct Accepted {
    stream: UnixStream,
    peer_creds: PeerCredentials,
    prologue: Vec<u8>,
    conn_id: u64,
    permit: OwnedSemaphorePermit,
    uid_slot: Option<Slot>,
    live: Live,
}

/// One accepted connection in the server's count, until it is dropped.
struct Live(Arc<AtomicUsize>);

impl Live {
    fn begin(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self(Arc::clone(count))
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Make `path` bindable: create a missing parent `0700`, refuse a
/// non-socket and a socket a listener answers on, remove a stale socket.
fn prepare_socket_path(path: &Path) -> Result<(), ServerError> {
    let display = || path.display().to_string();
    let bind_error = |source| ServerError::Bind { path: display(), source };
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        match std::fs::symlink_metadata(parent) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)
                    .map_err(bind_error)?;
            }
            Err(error) => return Err(bind_error(error)),
        }
    }
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.file_type().is_socket() => {
            Err(ServerError::NotASocket { path: display() })
        }
        Ok(_) => match std::os::unix::net::UnixStream::connect(path) {
            Ok(_) => Err(ServerError::AlreadyActive { path: display() }),
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
                std::fs::remove_file(path).map_err(bind_error)
            }
            Err(error) => Err(bind_error(error)),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(bind_error(error)),
    }
}

impl<F, R> IpcServer<F, R>
where
    F: Fn(ConnectionHandle) -> R + Send + Sync + 'static,
    R: FrameRouter,
{
    pub async fn bind(
        path: &Path,
        keypair: snow::Keypair,
        router_factory: F,
        server_config: ServerConfig,
    ) -> Result<Self, ServerError> {
        let config = server_config.session;
        let bind_error = |source| ServerError::Bind { path: path.display().to_string(), source };
        prepare_socket_path(path)?;
        let listener = UnixListener::bind(path).map_err(bind_error)?;
        let bound = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .and_then(|()| std::fs::symlink_metadata(path));
        let socket_identity = match bound {
            Ok(metadata) => (metadata.dev(), metadata.ino()),
            Err(error) => {
                drop(listener);
                if let Err(cleanup) = std::fs::remove_file(path) {
                    tracing::error!(path = %path.display(), error = %cleanup, "socket cleanup failed");
                }
                return Err(bind_error(error));
            }
        };
        tracing::info!(path = %path.display(), "IPC server bound");

        let max_connections = usize::try_from(config.max_connections).unwrap_or(usize::MAX).min(Semaphore::MAX_PERMITS);

        Ok(Self {
            listener,
            socket_path: path.to_owned(),
            socket_identity,
            shared: Arc::new(Shared {
                router_factory,
                config,
                accept_retry: server_config.accept_retry,
                handshake_config: server_config.handshake,
                admission: server_config.admission,
                audit: server_config.audit,
                keypair,
                local_creds: PeerCredentials::local(),
            }),
            next_conn_id: AtomicU64::new(1),
            conn_semaphore: Arc::new(Semaphore::new(max_connections)),
            live: Arc::new(AtomicUsize::new(0)),
            uid_tally: Tally::new(),
            cancel_token: CancellationToken::new(),
            _marker: std::marker::PhantomData,
        })
    }

    /// Serve until [`Self::cancel_token`] is cancelled; then end every
    /// session and handshake in progress and join every connection task
    /// before returning.
    ///
    /// # Errors
    ///
    /// `ConnectionTasks` naming every connection task that panicked, during
    /// the run (which ends it) or while it ended.
    pub async fn run(&self) -> Result<(), ServerError> {
        let sessions = self.cancel_token.child_token();
        let mut connections = JoinSet::new();
        let mut failures = Vec::new();
        'serve: loop {
            let permit = loop {
                tokio::select! {
                    biased;
                    () = self.cancel_token.cancelled() => break 'serve,
                    Some(joined) = connections.join_next(), if !connections.is_empty() => {
                        if let Err(error) = joined {
                            failures.push(error.to_string());
                            break 'serve;
                        }
                    }
                    permit = Arc::clone(&self.conn_semaphore).acquire_owned() => {
                        break permit.expect("connection semaphore is never closed");
                    }
                }
            };
            // After an accept that failed for want of a resource, nothing
            // is accepted until one may be free: a connection of this
            // server has ended, or the retry interval has passed (the
            // resource may be held elsewhere in the process, with no
            // event here when it is let go).
            let mut retry: Option<std::pin::Pin<Box<tokio::time::Sleep>>> = None;
            let stream = loop {
                tokio::select! {
                    biased;
                    () = self.cancel_token.cancelled() => break 'serve,
                    Some(joined) = connections.join_next(), if !connections.is_empty() => {
                        if let Err(error) = joined {
                            failures.push(error.to_string());
                            break 'serve;
                        }
                        retry = None;
                    }
                    () = async { retry.as_mut().expect("polled only while set").await }, if retry.is_some() => {
                        retry = None;
                    }
                    accepted = self.listener.accept(), if retry.is_none() => match accepted {
                        Ok((stream, _)) => break stream,
                        Err(error) => match AcceptFailure::of(&error) {
                            // The dialler's own: the next is accepted at once.
                            AcceptFailure::Connection => tracing::debug!(%error, "accept: connection gone before it was accepted"),
                            AcceptFailure::Resources => {
                                tracing::error!(
                                    %error, live = self.connection_count(), retry = ?self.shared.accept_retry,
                                    "accept failed for want of a resource",
                                );
                                retry = Some(Box::pin(tokio::time::sleep(self.shared.accept_retry)));
                            }
                        },
                    },
                }
            };

            let conn_id = self.next_conn_id.fetch_add(1, Ordering::Relaxed);
            let (peer_creds, prologue) = match bind_credentials(&stream, self.shared.local_creds) {
                Ok(bound) => bound,
                Err(error) => {
                    tracing::error!(conn_id, ?error, "peer credentials refused");
                    self.shared.record(conn_id, None, None, Decision::Failed { code: error.code(), detail: format!("{error:?}") });
                    continue;
                }
            };
            let uid_slot = match self.shared.config.max_connections_per_uid {
                None => None,
                Some(max) => match self.uid_tally.try_hold(SlotKey::Uid(peer_creds.uid), max) {
                    Some(slot) => Some(slot),
                    None => {
                        tracing::warn!(
                            conn_id, peer_pid = ?peer_creds.pid, peer_uid = peer_creds.uid, max,
                            "per-user connection limit reached, refusing",
                        );
                        self.shared.record(conn_id, Some(peer_creds),None, Decision::UserLimit { max });
                        continue;
                    }
                },
            };

            tracing::info!(conn_id, peer_pid = ?peer_creds.pid, peer_uid = peer_creds.uid, "client connected");

            let live = Live::begin(&self.live);
            let accepted = Accepted { stream, peer_creds, prologue, conn_id, permit, uid_slot, live };
            connections.spawn(serve::<F, R>(
                Arc::clone(&self.shared),
                accepted,
                sessions.child_token(),
            ));
        }

        sessions.cancel();
        while let Some(joined) = connections.join_next().await {
            if let Err(error) = joined {
                failures.push(error.to_string());
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(ServerError::ConnectionTasks { failures })
        }
    }

    pub fn socket_path(&self) -> &Path { &self.socket_path }
    pub fn cancel_token(&self) -> &CancellationToken { &self.cancel_token }
    /// The connections accepted and not yet ended, handshakes in progress
    /// included.
    pub fn connection_count(&self) -> usize {
        self.live.load(Ordering::Acquire)
    }
    /// The connections, handshakes in progress included, `uid` holds now.
    pub fn connections_of_uid(&self, uid: u32) -> u32 {
        self.uid_tally.held(&SlotKey::Uid(uid))
    }
    /// What the server's sessions count into (`SessionConfig::counters`).
    pub fn counters(&self) -> &Arc<BulkCounters> { &self.shared.config.counters }
}

/// One connection, from its handshake to its session's end. Everything it
/// holds (`accepted`'s permit and user slot, the admission's quota slots)
/// is released when it returns.
async fn serve<F, R>(shared: Arc<Shared<F>>, accepted: Accepted, token: CancellationToken)
where
    F: Fn(ConnectionHandle) -> R + Send + Sync + 'static,
    R: FrameRouter,
{
    // The permit, the user's slot and the place in the live count are
    // held to the end of this task, whichever way it ends.
    let Accepted { mut stream, peer_creds, prologue, conn_id, permit, uid_slot, live } = accepted;
    let local_creds = shared.local_creds;
    let config = shared.config.clone();

    socket::apply_socket_options(&stream, Some(config.socket_buffer_bytes), Some(config.socket_buffer_bytes));
    use crate::v4::clock::now;
    let mut setup = crate::v4::io::setup::SetupClock::start("listener", now());

    let peers = PeerPair { local: local_creds, remote: peer_creds };
    let observed = Observed::new(Arc::clone(&shared.admission));
    let handshake = listener_handshake(
        &mut stream, &shared.keypair, shared.handshake_config.clone(),
        &observed, peers, &prologue,
    );
    let hr = tokio::select! {
        biased;
        () = token.cancelled() => {
            shared.record(conn_id, Some(peer_creds),observed.peer_id(), Decision::Failed { code: FailureCode::ServerShutdown, detail: "server shut down".into() });
            return;
        }
        result = handshake => match result {
            Ok(hr) => hr,
            Err(e) => {
                tracing::warn!(
                    conn_id, peer_pid = ?peer_creds.pid, peer_uid = peer_creds.uid,
                    error = ?e, "handshake refused or failed",
                );
                let decision = match observed.refusal() {
                    Some(refusal) => Decision::Refused(refusal),
                    None => Decision::Failed { code: e.code(), detail: format!("{e:?}") },
                };
                // Recorded while the stream is still open: the dialler sees
                // the close only after the decision is on record.
                shared.record(conn_id, Some(peer_creds),observed.peer_id(), decision);
                return;
            }
        },
    };

    setup.stage("handshake", now());
    let principal = hr.principal.clone();
    tracing::info!(
        conn_id, peer_id = %hex::encode(hr.remote_peer_id),
        principal = principal.as_deref().unwrap_or("-"),
        clearance = ?hr.agreed_clearance, class = ?hr.class, "peer admitted",
    );
    let class = hr.class;
    let holds = hr.holds;
    let session_id = hr.session_id;
    let active_capabilities = hr.active_capabilities;
    let agreed_clearance = hr.agreed_clearance;
    let remote_peer_id = hr.remote_peer_id;
    let encoder = Arc::new(hr.encoder);

    // Shared-memory streaming: the sidechannel and this end's arena.
    let arena_bootstrap = match arena::bootstrap(&stream, &config, active_capabilities, conn_id).await {
        Ok(bootstrap) => bootstrap,
        Err(error) => {
            tracing::error!(conn_id, %error, "connection dropped");
            shared.record(
                conn_id, Some(peer_creds), Some(remote_peer_id),
                Decision::Failed { code: FailureCode::of_io(error.0.kind()), detail: error.to_string() },
            );
            return;
        }
    };
    setup.stage("sidechannel and arena offered", now());
    #[cfg(target_os = "linux")]
    let (offered, sidechannel) = (arena_bootstrap.offered.first().cloned(), arena_bootstrap.sidechannel.clone());

    // Convert stream
    let std_stream = match stream.into_std() {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(conn_id, error = %e, "socket conversion failed");
            shared.record(
                conn_id, Some(peer_creds), Some(remote_peer_id),
                Decision::Failed { code: FailureCode::of_io(e.kind()), detail: format!("socket conversion: {e}") },
            );
            return;
        }
    };
    // The session runs from here: its admission is on record before any
    // frame reaches the router.
    shared.record(
        conn_id, Some(peer_creds), Some(remote_peer_id),
        Decision::Admitted { principal: principal.clone(), clearance: agreed_clearance, class },
    );
    let owned_fd = Arc::new(std_stream);

    // Phase 1: prepare connection
    let mut prepared = connection::prepare_connection(
        ConnectionParams {
            owned_fd: Arc::clone(&owned_fd),
            encoder: Arc::clone(&encoder),
            decoder: hr.decoder,
            secret: hr.secret,
            keys: hr.keys,
            handshake_hash: hr.handshake_hash,
            role: SessionRole::Listener,
            agreed_aead: hr.agreed_aead,
            session_id,
            conn_id,
            local_peer_id: hr.local_peer_id,
            remote_peer_id,
            principal: principal.clone(),
            peer_credentials: peer_creds,
            agreed_clearance,
            active_capabilities,
            class,
            config,
            thread_name_prefix: "rti-v4".into(),
        },
        arena_bootstrap,
    );
    setup.stage("prepared, I/O threads spawned", now());

    // The arena's ArenaSetup is the connection's first outbound frame: it
    // precedes anything the application's router sends.
    #[cfg(target_os = "linux")]
    if let Some(offered) = &offered {
        let queued = offered.setup().map(|setup| prepared.outbound_tx.send(setup));
        if !matches!(queued, Some(Ok(()))) {
            tracing::warn!(conn_id, ?queued, "arena: ArenaSetup not sent, streaming inline");
            offered.refuse();
        }
    }

    // Construct StreamingSender + ConnectionHandle + router
    // using outbound_tx from prepared (breaks circular dep)
    #[cfg(target_os = "linux")]
    let streaming_sender = offered.map(|offered| {
        crate::v4::streaming::send::StreamingSender::new(Some(offered), 0, sidechannel, prepared.outbound_tx.clone())
    });

    let conn_handle = ConnectionHandle {
        outbound_tx: prepared.outbound_tx.clone(),
        bulk_sender: prepared.bulk_sender.clone(),
        #[cfg(target_os = "linux")]
        streaming_sender,
        conn_id, session_id,
        peer_id: remote_peer_id,
        principal,
        peer_credentials: peer_creds,
        agreed_clearance, active_capabilities,
        data_command_tx: prepared.data_command_tx.clone(),
    };
    let router: Arc<R> = Arc::new((shared.router_factory)(conn_handle));
    setup.stage("router made", now());

    let bulk_data_rx = prepared.bulk_data_rx.take()
        .expect("bulk_data_rx already taken");
    let bridge_router = Arc::clone(&router);
    let bridge_info = prepared.connection_info.clone();
    tokio::spawn(async move {
        let mut bulk_data_rx = bulk_data_rx;
        while let Some(signal) = bulk_data_rx.recv().await {
            match signal {
                crate::v4::io::control_loop::BulkDataSignal::Chunk { stream_id, chunk_index, data } => {
                    crate::v4::bulk::counters::DIAG_RECV_DELIVERED_BYTES
                        .fetch_add(data.len() as u64, std::sync::atomic::Ordering::Relaxed);
                    crate::v4::bulk::counters::DIAG_RECV_DELIVERED_FRAMES
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    bridge_router.on_bulk_chunk(&bridge_info, stream_id, chunk_index, &data);
                }
                // A transfer's end is told here, in the queue's order:
                // after every chunk of it the application is given.
                crate::v4::io::control_loop::BulkDataSignal::Complete { stream_id, transfer_id, total_bytes, total_chunks } => {
                    bridge_router.on_bulk_complete(&bridge_info, stream_id, transfer_id, total_bytes, total_chunks);
                }
                crate::v4::io::control_loop::BulkDataSignal::Failed { stream_id, transfer_id, reason } => {
                    bridge_router.on_bulk_failed(&bridge_info, stream_id, transfer_id, reason);
                }
            }
        }
    });

    // Phase 2: spawn lane tasks with the real router
    let runtime = connection::spawn_lanes(prepared, router);
    setup.stage("lanes spawned", now());
    setup.finish(conn_id);

    // The session's life: the capacity it holds is released after it.
    let superseded = tokio::select! {
        biased;
        () = token.cancelled() => false,
        () = runtime.lane_cancel.cancelled() => false,
        () = holds.superseded() => true,
    };
    if superseded {
        tracing::info!(conn_id, "session superseded by a newer session of its peer");
        shared.record(conn_id, Some(peer_creds),Some(remote_peer_id), Decision::Superseded);
    }
    tracing::info!(conn_id, "session ended");
    connection::shutdown_connection(runtime).await;
    drop(owned_fd);
    // Released, then recorded: from the record on, a dialler that waited
    // for any of it is admitted.
    drop((holds, uid_slot, permit, live));
    shared.record(conn_id, Some(peer_creds), Some(remote_peer_id), Decision::Ended);
}

impl<F, R> Drop for IpcServer<F, R>
where
    F: Fn(ConnectionHandle) -> R + Send + Sync + 'static,
    R: FrameRouter,
{
    fn drop(&mut self) {
        self.cancel_token.cancel();
        match std::fs::symlink_metadata(&self.socket_path) {
            Ok(metadata) if (metadata.dev(), metadata.ino()) == self.socket_identity => {
                if let Err(error) = std::fs::remove_file(&self.socket_path) {
                    tracing::error!(path = %self.socket_path.display(), %error, "IPC socket removal failed");
                } else {
                    tracing::info!(path = %self.socket_path.display(), "IPC socket removed");
                }
            }
            Ok(_) => {
                tracing::info!(path = %self.socket_path.display(), "IPC socket path now names another file, left in place");
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::error!(path = %self.socket_path.display(), %error, "IPC socket inspection failed");
            }
        }
    }
}
