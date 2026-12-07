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
mod delivery;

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
use crate::v4::client::send::Calls;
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
    keypair: crate::v4::crypto::noise::StaticKeypair,
    local_creds: PeerCredentials,
    /// The server's live sessions, for an event published to all of them.
    topics: crate::v4::topics::Topics,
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
    /// Bind the listening socket at `path`, readable and writable by its
    /// owner alone. Nothing is accepted until [`Self::run`].
    ///
    /// # Errors
    ///
    /// `AlreadyActive` when a listener answers at `path`; `Bind` when the
    /// socket cannot be bound or its mode set.
    ///
    /// # Panics
    ///
    /// Outside a Tokio runtime: the listener registers with the runtime's
    /// reactor as it is bound.
    pub fn bind(
        path: &Path,
        keypair: crate::v4::crypto::noise::StaticKeypair,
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
                topics: crate::v4::topics::Topics::default(),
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
                Some(max) => {
                    let Some(slot) = self.uid_tally.try_hold(SlotKey::Uid(peer_creds.uid), max) else {
                        tracing::warn!(
                            conn_id, peer_pid = ?peer_creds.pid, peer_uid = peer_creds.uid, max,
                            "per-user connection limit reached, refusing",
                        );
                        self.shared.record(conn_id, Some(peer_creds), None, Decision::UserLimit { max });
                        continue;
                    };
                    Some(slot)
                }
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
    /// The server's live sessions as a publisher: an event published
    /// through it goes to every session whose peer subscribed to its
    /// topic (`topics::Topics::publish`). A handle: it may be cloned and
    /// kept, and outlives no session.
    #[must_use]
    pub fn topics(&self) -> crate::v4::topics::Topics { self.shared.topics.clone() }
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

    // This end's calls to the peer and the record they are settled from:
    // what a dialler's client has, the session's one of each
    // (`ConnectionPrepared::send`).
    let calls = Arc::clone(&prepared.send.calls);
    let conn_handle = ConnectionHandle {
        outbound_tx: prepared.outbound_tx.clone(),
        bulk_sender: prepared.bulk_sender.clone(),
        publisher: prepared.publisher.clone(),
        calls: Arc::clone(&prepared.send),
        #[cfg(target_os = "linux")]
        streaming_sender,
        conn_id, session_id,
        peer_id: remote_peer_id,
        principal,
        peer_credentials: peer_creds,
        agreed_clearance, active_capabilities,
        data_command_tx: prepared.data_command_tx.clone(),
        audit_links: Arc::clone(&prepared.audit_links),
    };
    let router: Arc<R> = Arc::new((shared.router_factory)(conn_handle));
    setup.stage("router made", now());

    // Inbound transfers reach the router stream by stream (`delivery`).
    let bulk_data_rx = prepared.bulk_data_rx.take().expect("a prepared connection has its bulk channel");
    let delivery_router: Arc<dyn FrameRouter> = router.clone();
    tokio::spawn(delivery::run(bulk_data_rx, delivery_router, prepared.connection_info.clone()));

    // Among the server's live sessions from here to this task's end: an
    // event published to all of them reaches this one's peer once it has
    // subscribed, which it can only do once the lanes run.
    let live_session = shared.topics.live(conn_id, prepared.publisher.clone());

    // Phase 2: spawn lane tasks with the real router, behind the settling
    // of this end's calls.
    let runtime = connection::spawn_lanes(prepared, Arc::new(Settling { calls, application: router }));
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
    let outcome = runtime.outcome.clone();
    // Ending: published to no longer.
    drop(live_session);
    connection::shutdown_connection(runtime).await;
    // Every lane has returned: the reason, if any gave one, is final.
    tracing::info!(conn_id, outcome = ?*outcome.borrow(), "session ended");
    drop(owned_fd);
    // Released, then recorded: from the record on, a dialler that waited
    // for any of it is admitted.
    drop((holds, uid_slot, permit, live));
    shared.record(conn_id, Some(peer_creds), Some(remote_peer_id), Decision::Ended);
}

/// A listener's router as its session's lanes have it: every frame goes
/// to the application's router, as it would without this; an answer of
/// the peer's to a call of this end's (`ConnectionHandle::request_reply`,
/// `send_request`, `send_bulk`) also settles whoever waits for it, and the
/// session's end releases every waiter left. The application's router is
/// told of an answer whether or not a call awaited it.
struct Settling<R> {
    calls: Arc<Calls>,
    application: Arc<R>,
}

impl<R: FrameRouter> FrameRouter for Settling<R> {
    fn on_request(&self, info: &crate::v4::router::ConnectionInfo, request: crate::v4::router::Request) -> crate::v4::router::Delivery {
        self.application.on_request(info, request)
    }

    fn on_notify(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        message_id: uuid::Uuid,
        sender_clearance: crate::v4::wire::clearance::Clearance,
        payload: bytes::Bytes,
    ) -> crate::v4::router::Delivery {
        self.application.on_notify(info, message_id, sender_clearance, payload)
    }

    fn on_publish(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        topic_hash: &[u8; 32],
        event_seq: u32,
        sender_clearance: crate::v4::wire::clearance::Clearance,
        payload: bytes::Bytes,
    ) -> crate::v4::router::Delivery {
        self.application.on_publish(info, topic_hash, event_seq, sender_clearance, payload)
    }

    fn on_subscribed(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        subscription_id: uuid::Uuid,
        topics: &mut dyn Iterator<Item = [u8; 32]>,
    ) {
        self.application.on_subscribed(info, subscription_id, topics);
    }

    fn on_subscription_refused(&self, info: &crate::v4::router::ConnectionInfo, subscription_id: uuid::Uuid, reason: FailureCode) {
        self.application.on_subscription_refused(info, subscription_id, reason);
    }

    fn on_unsubscribed(&self, info: &crate::v4::router::ConnectionInfo, subscription_id: uuid::Uuid) {
        self.application.on_unsubscribed(info, subscription_id);
    }

    fn on_reply(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        message_id: uuid::Uuid,
        correlation_id: uuid::Uuid,
        status_phase: u32,
        payload: bytes::Bytes,
    ) {
        self.calls.answered(correlation_id, status_phase, &payload);
        self.application.on_reply(info, message_id, correlation_id, status_phase, payload);
    }

    fn on_reject(&self, info: &crate::v4::router::ConnectionInfo, rejected_message_id: uuid::Uuid, reason_code: FailureCode, detail: &str) {
        self.calls.rejected(rejected_message_id, reason_code, detail);
        self.application.on_reject(info, rejected_message_id, reason_code, detail);
    }

    fn on_bulk_complete(&self, info: &crate::v4::router::ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32) {
        self.application.on_bulk_complete(info, stream_id, transfer_id, total_bytes, total_chunks);
    }

    fn on_bulk_failed(&self, info: &crate::v4::router::ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, reason: &str) {
        self.application.on_bulk_failed(info, stream_id, transfer_id, reason);
    }

    fn on_bulk_suspended(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        held: crate::v4::stream::resume::Held,
    ) {
        self.application.on_bulk_suspended(info, stream_id, transfer_id, held);
    }

    fn on_bulk_resume(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        held: crate::v4::stream::resume::Held,
    ) -> crate::v4::router::Delivery {
        self.application.on_bulk_resume(info, stream_id, transfer_id, held)
    }

    fn on_bulk_held(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        held: crate::v4::stream::resume::Held,
    ) {
        self.application.on_bulk_held(info, stream_id, transfer_id, held);
    }

    fn on_bulk_acknowledged(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        total_bytes: u64,
        total_chunks: u32,
    ) {
        self.calls.transfer_acknowledged(stream_id, transfer_id, total_bytes, total_chunks);
        // A message's body is the session's own transfer: the application
        // sent a message, and is told of that message.
        if !crate::v4::wire::constants::carries_a_body(stream_id) {
            self.application.on_bulk_acknowledged(info, stream_id, transfer_id, total_bytes, total_chunks);
        }
    }

    fn on_bulk_refused(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        stream_id: u8,
        transfer_id: Option<uuid::Uuid>,
        reason_code: FailureCode,
        chunk_index: u32,
        detail: &str,
    ) {
        self.calls.transfer_refused(stream_id, transfer_id, reason_code, chunk_index, detail);
        if !crate::v4::wire::constants::carries_a_body(stream_id) {
            self.application.on_bulk_refused(info, stream_id, transfer_id, reason_code, chunk_index, detail);
        }
    }

    fn on_bulk_reference(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        content_hash: &[u8; 32],
        total_bytes: u64,
    ) -> crate::v4::router::Delivery {
        self.application.on_bulk_reference(info, stream_id, transfer_id, content_hash, total_bytes)
    }

    fn on_content_revoked(&self, info: &crate::v4::router::ConnectionInfo, content_hash: &[u8; 32]) {
        self.application.on_content_revoked(info, content_hash);
    }

    fn on_bulk_chunk(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        chunk_index: u32,
        data: crate::v4::stream::flow_control::HeldBuf,
    ) {
        self.application.on_bulk_chunk(info, stream_id, transfer_id, chunk_index, data);
    }

    /// The application's router is told the messages acknowledged, and
    /// this end's waiters on them are settled: the ids are read once, for
    /// both.
    fn on_ack(&self, info: &crate::v4::router::ConnectionInfo, message_ids: &mut dyn Iterator<Item = uuid::Uuid>) {
        let mut settled = message_ids.inspect(|id| self.calls.acknowledged(&mut std::iter::once(*id)));
        self.application.on_ack(info, &mut settled);
        // Those the application's router did not take from the iterator.
        settled.for_each(drop);
    }

    fn on_connection_state_change(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        old_phase: crate::v4::router::ConnectionPhase,
        new_phase: crate::v4::router::ConnectionPhase,
    ) {
        self.application.on_connection_state_change(info, old_phase, new_phase);
    }

    /// Every caller is told, with how the session ended, before the
    /// application is told the end.
    fn on_session_ended(&self, info: &crate::v4::router::ConnectionInfo, outcome: &crate::v4::io::read_task::SessionOutcome) {
        self.calls.session_ended(outcome);
        self.application.on_session_ended(info, outcome);
    }

    fn on_arena_write(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        shmref: &crate::v4::streaming::SharedMemRef,
        data: crate::v4::streaming::SlotData<'_>,
    ) {
        self.application.on_arena_write(info, shmref, data);
    }

    fn on_dmabuf_ref(
        &self,
        info: &crate::v4::router::ConnectionInfo,
        dmabuf: &crate::v4::streaming::dmabuf::DmaBufRef,
        buffer: std::os::unix::io::OwnedFd,
        fence: Option<std::os::unix::io::OwnedFd>,
    ) {
        self.application.on_dmabuf_ref(info, dmabuf, buffer, fence);
    }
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
