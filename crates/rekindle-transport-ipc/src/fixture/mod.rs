//! SSOT test/bench infrastructure for IPC transport.
//!
//! Provides `IpcFixture` — a single type that owns the complete lifecycle
//! of a connected server+client pair. Used by both `#[tokio::test]` tests
//! and criterion benchmarks: every connected pair is stood up here.
//!
//! What is not a connected pair is not the fixture's: a test whose subject
//! is the listener's own binding (`IpcServer::bind` refusing a path,
//! replacing a stale socket) calls it, and a test that needs a peer no
//! correct end is (one silent or deaf after its handshake) writes that
//! peer with the handshake functions, taking this module's configuration
//! (`IpcFixtureConfig`, [`handshake_config`]) so that what it negotiates
//! is what the fixture's pairs do.

mod config;
mod events;
mod handshake;
mod pipeline;
pub mod router;

pub use config::{IpcFixtureConfig, BENCH_TIMEOUT, TEST_TIMEOUT};
pub use events::{observed, Events};
pub use handshake::{Handshake, Sides};
pub use pipeline::{FramePipeline, PipelineFrame, ReceiveError};
pub use router::{HeldDeliveries, MockRouter, ReplyRouter};

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio_util::sync::CancellationToken;

use crate::v4::client::{IpcClient, ReplyPayload, RequestReplyError};
use crate::v4::config::ServerConfig;
use crate::v4::crypto::noise::generate_keypair;
use crate::v4::server::{ConnectionHandle, IpcServer};
use crate::v4::session::handshake::HandshakeConfig;
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;

/// A connected server+client pair with full lifecycle ownership.
///
/// All `IpcClient` methods are delegated through `IpcFixture` — no
/// direct field access to `client`. Tests call `f.send_request(...)`,
/// benches call `f.block_on(f.send_request(...))`.
///
/// For graceful shutdown (GOODBYE frame), use `f.take_client().shutdown().await`.
/// For abrupt cleanup, just drop the fixture — `Drop` cancels the server.
pub struct IpcFixture {
    /// The connected client. Private — accessed through delegation methods.
    /// Option to allow take_client() for graceful shutdown tests.
    client: Option<IpcClient>,
    /// Shared MockRouter — captures every delivery across all connections.
    pub router: Arc<MockRouter>,
    /// What both ends of the pair count into: their heartbeat and audit
    /// events, to wait on (`BulkCounters::until`).
    pub counters: Arc<crate::v4::bulk::counters::BulkCounters>,
    /// First connection's handle — exposes outbound_tx and bulk_sender.
    pub conn_handle: Arc<Mutex<Option<ConnectionHandle>>>,
    /// The server's sessions as a publisher (`IpcServer::topics`).
    pub topics: crate::v4::topics::Topics,
    /// Server cancellation token.
    pub cancel: CancellationToken,
    /// Owned tokio runtime (Some for bench, None for test).
    runtime: Option<tokio::runtime::Runtime>,
    /// Server task handle: aborted when the fixture is dropped.
    task: tokio::task::JoinHandle<()>,
    /// Temp directory holding the Unix socket.
    _tempdir: tempfile::TempDir,
    /// Server public key (for additional client connections).
    server_pub: [u8; 32],
    /// The client's static key: a later connection made with it is the
    /// same peer to the server ([`Self::connect_again`]).
    client_key: crate::v4::crypto::noise::StaticKeypair,
    /// Socket path (for additional client connections).
    socket_path: std::path::PathBuf,
    /// Config used (for additional client connections).
    config: IpcFixtureConfig,
}

impl IpcFixture {
    /// Connect a server+client pair asynchronously.
    /// For use inside `#[tokio::test]` where the caller owns the runtime.
    pub async fn connect(config: IpcFixtureConfig) -> Self {
        let tempdir = tempfile::tempdir().expect("tempdir creation failed");
        let socket_path = tempdir.path().join("fixture.sock");
        let server_keypair = generate_keypair().expect("server keypair failed");
        let client_keypair = generate_keypair().expect("client keypair failed");
        let server_pub: [u8; 32] = server_keypair.public.clone().try_into().expect("pubkey 32 bytes");

        let server_config = config.to_server_config();
        let session_config = server_config.session.clone();
        let hs_config = server_config.handshake.clone();
        // Both ends count into the one set: the client is given the
        // server's session configuration.
        let counters = Arc::clone(&server_config.session.counters);

        let shared_router = MockRouter::new();
        let shared_router_ref = Arc::clone(&shared_router);
        let first_conn_handle: Arc<Mutex<Option<ConnectionHandle>>> =
            Arc::new(Mutex::new(None));
        let first_conn_ref = Arc::clone(&first_conn_handle);
        // The listener makes its router on its own schedule, after the
        // dialler's connect may have returned: the fixture is connected
        // once the listener's handle is here.
        let listening = Arc::new(tokio::sync::Notify::new());
        let listening_ref = Arc::clone(&listening);

        let (cancel, task, topics) = serve(
            &socket_path,
            server_keypair,
            move |conn_handle: ConnectionHandle| {
                let mut slot = first_conn_ref.lock();
                if slot.is_none() {
                    *slot = Some(conn_handle);
                    listening_ref.notify_one();
                }
                drop(slot);
                ReplyRouter { router: Arc::clone(&shared_router_ref) }
            },
            server_config,
        );

        let client = IpcClient::connect(
            &socket_path, &server_pub, &client_keypair,
            session_config, hs_config,
        ).await.expect("client connect failed");
        tokio::time::timeout(TEST_TIMEOUT, listening.notified())
            .await
            .expect("the listener makes the connection's router");

        // Warmup
        for _ in 0..config.warmup_count {
            client.send_request(b"warmup", client.agreed_clearance(), BENCH_TIMEOUT).await
                .expect("warmup request failed");
        }

        Self {
            client: Some(client),
            router: shared_router,
            counters,
            conn_handle: first_conn_handle,
            topics,
            cancel,
            runtime: None,
            task,
            _tempdir: tempdir,
            server_pub,
            client_key: client_keypair,
            socket_path,
            config,
        }
    }

    /// Connect to the same server again as the same peer: with the first
    /// client's static key, so what the server keeps for that peer (its
    /// suspended transfers) is this connection's to continue. The first
    /// client is unaffected; a test that means it gone takes and drops it.
    pub async fn connect_again(&self) -> IpcClient {
        IpcClient::connect(
            &self.socket_path,
            &self.server_pub,
            &self.client_key,
            self.config.to_session_config(),
            self.config.to_handshake_config(),
        )
        .await
        .expect("the same peer connects again")
    }

    /// Connect a server+client pair synchronously with an owned runtime.
    /// For use in criterion bench closures where `b.iter()` needs `block_on`.
    pub fn connect_blocking(config: IpcFixtureConfig) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(config.worker_threads)
            .enable_all()
            .build()
            .expect("runtime build failed");

        let mut fixture = rt.block_on(Self::connect(config));
        fixture.runtime = Some(rt);
        fixture
    }

    /// Run an async future on the fixture's owned runtime.
    /// Panics if the fixture was created with `connect()` (no owned runtime).
    pub fn block_on<F: std::future::Future>(&self, f: F) -> F::Output {
        self.runtime.as_ref()
            .expect("block_on requires connect_blocking (owned runtime)")
            .block_on(f)
    }

    /// Connect an additional client to the same server.
    /// For multi-client tests (lifecycle, adversarial, handshake).
    pub async fn connect_additional_client(&self) -> IpcClient {
        let ckp = generate_keypair().expect("client keypair failed");
        let session_config = self.config.to_session_config();
        IpcClient::connect(
            &self.socket_path, &self.server_pub, &ckp,
            session_config, self.config.to_handshake_config(),
        ).await.expect("additional client connect failed")
    }

    /// Bind and run a server from `server_config` (admission, audit,
    /// limits; `IpcFixtureConfig::to_server_config` for the presets),
    /// without connecting a client.
    ///
    /// # Panics
    ///
    /// When the bind fails, or outside a Tokio runtime.
    pub fn bind_server(
        socket_path: &Path,
        keypair: crate::v4::crypto::noise::StaticKeypair,
        server_config: ServerConfig,
    ) -> BoundServer {
        let shared_router = MockRouter::new();
        let shared_router_ref = Arc::clone(&shared_router);
        let counters = Arc::clone(&server_config.session.counters);
        let connections: Arc<Mutex<Vec<ConnectionHandle>>> = Arc::default();
        let connections_ref = Arc::clone(&connections);
        let (cancel, task, topics) = serve(
            socket_path,
            keypair,
            move |conn_handle: ConnectionHandle| {
                connections_ref.lock().push(conn_handle);
                observed().happened();
                ReplyRouter { router: Arc::clone(&shared_router_ref) }
            },
            server_config,
        );
        BoundServer { router: shared_router, counters, connections, topics, cancel, task }
    }

    /// The listener's handle on the first connection: what a server's
    /// application acts on its peer through.
    ///
    /// # Panics
    ///
    /// When no client has connected.
    #[must_use]
    pub fn listener(&self) -> ConnectionHandle {
        self.conn_handle.lock().clone().expect("conn_handle not populated — connect a client first")
    }

    /// Access the first connection's StreamingSender (for server→client streaming).
    #[cfg(target_os = "linux")]
    pub fn streaming_sender(&self) -> Option<crate::v4::streaming::send::StreamingSender> {
        self.conn_handle.lock().as_ref()
            .and_then(|h| h.streaming_sender.clone())
    }

    /// Access the first connection's BulkSender (for server→client bench).
    pub fn bulk_sender(&self) -> crate::v4::bulk::send::BulkSender {
        self.listener().bulk_sender
    }

    /// Access the first connection's outbound_tx (for server→client datagram bench).
    pub fn outbound_tx(&self) -> crate::v4::wire::outbound::OutboundSender {
        self.listener().outbound_tx
    }

    /// What the listener states of its inbound audit chain now
    /// (`ConnectionHandle::inbound_chain`): for a test that writes the
    /// listener's acknowledgements by hand, which state that chain.
    pub fn listener_inbound_chain(&self) -> crate::v4::audit::chain::Statement {
        self.listener().inbound_chain()
    }

    /// Internal accessor — panics if client was taken.
    fn client(&self) -> &IpcClient {
        self.client.as_ref().expect("client already taken via take_client()")
    }

    /// Take ownership of the client for graceful shutdown (GOODBYE frame).
    /// The fixture continues to own the server — Drop still cancels it.
    /// Panics if called twice.
    pub fn take_client(&mut self) -> IpcClient {
        self.client.take().expect("client already taken via take_client()")
    }

    // ── IpcClient delegation ─────────────────────────────────────

    pub fn session_id(&self) -> uuid::Uuid { self.client().session_id() }
    pub fn agreed_clearance(&self) -> Clearance { self.client().agreed_clearance() }
    pub fn active_capabilities(&self) -> CapabilityBits { self.client().active_capabilities() }
    pub fn phase(&self) -> crate::v4::client::ClientPhase { self.client().phase() }

    /// Completes when the client's session has ended (`IpcClient::closed`).
    pub async fn closed(&self) -> crate::v4::io::read_task::SessionOutcome {
        self.client().closed().await
    }

    /// How the client's session ended, if it has (`IpcClient::close_reason`).
    #[must_use]
    pub fn close_reason(&self) -> Option<crate::v4::io::read_task::SessionOutcome> {
        self.client().close_reason()
    }

    /// Send a request from the client at the clearance the session agreed
    /// (`IpcClient::send_request`).
    pub async fn send_request(&self, payload: &[u8], ack_timeout: Duration) -> Result<crate::v4::client::SendDelivered, crate::v4::client::SendError> {
        self.client().send_request(payload, self.agreed_clearance(), ack_timeout).await
    }

    /// Ask from the client at the clearance the session agreed
    /// (`IpcClient::request_reply`).
    pub async fn request_reply(&self, payload: &[u8], timeout: Duration) -> Result<ReplyPayload, RequestReplyError> {
        self.client().request_reply(payload, self.agreed_clearance(), timeout).await
    }

    /// Notify from the client at the clearance the session agreed
    /// (`IpcClient::send_notify`).
    pub async fn send_notify(&self, payload: &[u8]) -> Result<(), crate::v4::client::ClientError> {
        self.client().send_notify(payload, self.agreed_clearance()).await
    }

    /// The next request the listener sent the client's application, with
    /// its answer: what comes before it on the client's queue is passed
    /// over.
    ///
    /// # Panics
    ///
    /// When the session ends, or [`TEST_TIMEOUT`] passes, before one
    /// arrives.
    pub async fn asked(&self) -> crate::v4::router::Request {
        let taken = tokio::time::timeout(TEST_TIMEOUT, async {
            loop {
                match self.client().recv().await {
                    Some(crate::v4::client::Inbound::Request(request)) => break request,
                    Some(_) => {}
                    None => panic!("the session ended before the request arrived"),
                }
            }
        });
        taken.await.expect("the listener's request arrives within the deadline")
    }

    /// Send a copy of `payload` as a transfer of a name made here: the
    /// caller keeps its bytes to compare with what arrives, and does not
    /// mean to continue the transfer.
    pub async fn send_bulk(
        &self,
        stream_id: u8,
        payload: &[u8],
        deadline: impl Into<crate::v4::client::TransferDeadline>,
    ) -> Result<crate::v4::client::BulkDelivered, crate::v4::client::BulkError> {
        self.send_bulk_as(stream_id, uuid::Uuid::now_v7(), payload, deadline).await
    }

    /// Send a copy of `payload` as the transfer `transfer_id`
    /// (`IpcClient::send_bulk`), which a later [`Self::resume_bulk`]
    /// continues.
    pub async fn send_bulk_as(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: &[u8],
        deadline: impl Into<crate::v4::client::TransferDeadline>,
    ) -> Result<crate::v4::client::BulkDelivered, crate::v4::client::BulkError> {
        self.client().send_bulk(stream_id, transfer_id, bytes::Bytes::copy_from_slice(payload), deadline).await
    }

    /// Continue the transfer `transfer_id` of `payload`
    /// (`IpcClient::resume_bulk`).
    pub async fn resume_bulk(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: &[u8],
        deadline: impl Into<crate::v4::client::TransferDeadline>,
    ) -> Result<crate::v4::client::BulkDelivered, crate::v4::client::BulkError> {
        self.client().resume_bulk(stream_id, transfer_id, bytes::Bytes::copy_from_slice(payload), deadline).await
    }

    pub async fn forget_suspended(&self, transfer_id: uuid::Uuid) -> Result<(), crate::v4::io::control_loop::lane::data::ConnectionClosed> {
        self.client().forget_suspended(transfer_id).await
    }

    pub async fn send_bulk_reference(
        &self,
        stream_id: u8,
        content_hash: [u8; 32],
        total_bytes: u64,
        ack_timeout: Duration,
    ) -> Result<crate::v4::client::BulkDelivered, crate::v4::client::BulkError> {
        self.client().send_bulk_reference(stream_id, content_hash, total_bytes, ack_timeout).await
    }

    pub fn set_content_holder(&self, holds: impl Fn(&[u8; 32], u64) -> bool + Send + Sync + 'static) {
        self.client().set_content_holder(holds);
    }

    pub async fn revoke_content(&self, content_hash: [u8; 32]) -> Result<(), crate::v4::client::ClientError> {
        self.client().revoke_content(content_hash).await
    }

    pub async fn subscribe(
        &self,
        topics: &[crate::v4::topics::Topic],
        conditions: &[u8],
        within: Duration,
    ) -> Result<crate::v4::client::Subscription, crate::v4::client::SubscribeError> {
        self.client().subscribe(topics, conditions, within).await
    }

    /// Publish from the client to the listener, at the clearance the
    /// session agreed (`IpcClient::publish`).
    pub fn publish(
        &self,
        topic: &crate::v4::topics::Topic,
        payload: &[u8],
    ) -> Result<crate::v4::topics::Published, crate::v4::topics::PublishError> {
        self.client().publish(topic, self.agreed_clearance(), payload)
    }

    pub async fn rotate_keys(&self) -> Result<(), crate::v4::client::RotateError> {
        self.client().rotate_keys().await
    }

    pub fn cancel_bulk(&self, stream_id: u8) {
        self.client().cancel_bulk(stream_id);
    }

    pub fn abandon_bulk(&self, stream_id: u8, transfer_id: uuid::Uuid, reason: crate::v4::wire::failure::FailureCode) {
        self.client().abandon_bulk(stream_id, transfer_id, reason);
    }

    pub async fn recv(&self) -> Option<crate::v4::client::Inbound> {
        self.client().recv().await
    }

    pub async fn recv_bulk_chunk(&self) -> Option<crate::v4::client::BulkChunk> {
        self.client().recv_bulk_chunk().await
    }

    pub async fn recv_bulk(&self) -> Option<(u8, Result<Vec<u8>, crate::v4::client::BulkError>)> {
        self.client().recv_bulk().await
    }

    pub async fn abandon_inbound(&self, stream_id: u8) -> Result<(), crate::v4::io::control_loop::lane::data::ConnectionClosed> {
        self.client().abandon_inbound(stream_id).await
    }

    pub async fn send_raw_outbound(&self, frame: crate::v4::wire::outbound::OutboundFrame) -> Result<(), crate::v4::client::ClientError> {
        self.client().send_raw_outbound(frame).await
    }
}

impl Drop for IpcFixture {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.task.abort();
    }
}

/// A bound server without a connected client.
/// For tests that manually connect clients (wrong-key, max-connections).
pub struct BoundServer {
    pub router: Arc<MockRouter>,
    /// The server's counters (`BulkCounters::until`).
    pub counters: Arc<crate::v4::bulk::counters::BulkCounters>,
    /// The listener's handle on each connection it admitted, in the order
    /// their routers were made: what the server's application acts on each
    /// peer through. A handle's arrival is an event tests wait on
    /// ([`observed`]).
    pub connections: Arc<Mutex<Vec<ConnectionHandle>>>,
    /// The server's sessions as a publisher (`IpcServer::topics`).
    pub topics: crate::v4::topics::Topics,
    pub cancel: CancellationToken,
    /// The server's task: aborted when this is dropped.
    task: tokio::task::JoinHandle<()>,
}

impl Drop for BoundServer {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.task.abort();
    }
}

/// Bind a server at `socket_path` and run it on a task of its own; with
/// its cancel token and its task, the server's sessions as a publisher
/// (`IpcServer::topics`). The listener is bound before this returns, so a
/// dial queues in the kernel's backlog until the server accepts it.
///
/// # Panics
///
/// When the bind fails, or outside a Tokio runtime; the task panics when
/// the server's run fails.
fn serve<F, R>(
    socket_path: &Path,
    keypair: crate::v4::crypto::noise::StaticKeypair,
    router_factory: F,
    server_config: ServerConfig,
) -> (CancellationToken, tokio::task::JoinHandle<()>, crate::v4::topics::Topics)
where
    F: Fn(ConnectionHandle) -> R + Send + Sync + 'static,
    R: crate::v4::router::FrameRouter,
{
    let server = IpcServer::bind(socket_path, keypair, router_factory, server_config).expect("server bind failed");
    let cancel = server.cancel_token().clone();
    let topics = server.topics();
    let task = tokio::spawn(async move {
        if let Err(e) = server.run().await {
            panic!("server run failed: {e}");
        }
    });
    (cancel, task, topics)
}

/// The handshake config of the test preset
/// (`IpcFixtureConfig::to_handshake_config`), for a test that dials a
/// server by hand.
pub fn handshake_config() -> HandshakeConfig {
    IpcFixtureConfig::for_test().to_handshake_config()
}

/// Generate a test/bench payload of the given size.
pub fn payload(size: usize) -> Vec<u8> {
    (0..=250u8).cycle().take(size).collect()
}

/// The process's resident memory in bytes, after the allocator has given
/// back what it holds free: from `/proc/self/statm`.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub fn get_rss_bytes() -> usize {
    // SAFETY: malloc_trim takes no pointer and may be called at any time;
    // it returns free heap pages to the kernel.
    unsafe { libc::malloc_trim(0) };

    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|statm| statm.split_whitespace().nth(1)?.parse::<usize>().ok())
        .map_or(0, |pages| pages * crate::v4::streaming::memfd::page_size())
}

/// How many physical cores the machine has, as the transport's workers
/// count them (`crypto::pool::cached_physical_cores`); never fewer than 2.
pub fn phys_cores() -> usize {
    crate::v4::crypto::pool::cached_physical_cores().len().max(2)
}

/// Once-guarded tracing init for tests.
/// Uses `with_test_writer()` so output integrates with `cargo test --nocapture`.
pub fn init_tracing() {
    use std::sync::Once;
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = tracing_subscriber::fmt()
            .with_test_writer()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn"))
            )
            .try_init();
    });
}
