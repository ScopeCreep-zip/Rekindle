//! Listener lifetime over a real socket: safe binding, removal only of the
//! server's own socket, joined shutdown that ends live sessions, connection
//! task panics reported, and a restarted peer superseding its predecessor.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rekindle_transport_ipc::v4::client::IpcClient;
use rekindle_transport_ipc::v4::config::ServerConfig;
use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
use rekindle_transport_ipc::v4::server::{ConnectionHandle, IpcServer, ServerError};
use rekindle_transport_ipc::v4::session::admission::{
    AdmissionAudit, Decision, PeerAdmission, Quota, SameUid,
};
use rekindle_transport_ipc::v4::wire::clearance::Clearance;

use super::harness::*;

const DEADLINE: Duration = Duration::from_secs(5);

fn server_config() -> ServerConfig {
    IpcFixtureConfig::for_test().to_server_config()
}

type Factory = Box<dyn Fn(ConnectionHandle) -> ReplyRouter + Send + Sync>;

fn replying() -> Factory {
    let router = MockRouter::new();
    Box::new(move |conn_handle| ReplyRouter { router: Arc::clone(&router), conn_handle })
}

async fn bind(path: &Path, config: ServerConfig) -> (Result<IpcServer<Factory, ReplyRouter>, ServerError>, [u8; 32]) {
    let keypair = generate_keypair().unwrap();
    let public: [u8; 32] = keypair.public.clone().try_into().unwrap();
    (IpcServer::bind(path, keypair, replying(), config).await, public)
}

#[tokio::test]
async fn binding_refuses_a_path_that_is_not_a_socket_and_leaves_it() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bus.sock");
    std::fs::write(&path, b"keep").unwrap();
    let (bound, _) = bind(&path, server_config()).await;
    assert!(matches!(bound, Err(ServerError::NotASocket { .. })), "{:?}", bound.err());
    assert_eq!(std::fs::read(&path).unwrap(), b"keep");
}

#[tokio::test]
async fn binding_refuses_a_socket_a_listener_answers_on() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bus.sock");
    let (first, public) = bind(&path, server_config()).await;
    let first = Arc::new(first.unwrap());
    let running = Arc::clone(&first);
    let task = tokio::spawn(async move { running.run().await });
    let (second, _) = bind(&path, server_config()).await;
    assert!(matches!(second, Err(ServerError::AlreadyActive { .. })), "{:?}", second.err());
    // The first server still answers.
    let client = connect(&path, &public, &generate_keypair().unwrap()).await.expect("connects");
    client.send_request(b"still", TEST_TIMEOUT).await.unwrap();
    client.shutdown().await;
    first.cancel_token().cancel();
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn binding_replaces_a_stale_socket_and_creates_a_private_parent() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("created/runtime");
    let path = parent.join("bus.sock");
    std::fs::create_dir_all(&parent).unwrap();
    // A socket left by a process that exited: present, refusing connections.
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    let (bound, _) = bind(&path, server_config()).await;
    drop(bound.expect("a stale socket is replaced"));

    let fresh = dir.path().join("fresh/runtime/bus.sock");
    let (bound, _) = bind(&fresh, server_config()).await;
    let server = bound.unwrap();
    let mode = std::fs::metadata(fresh.parent().unwrap()).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode & 0o077, 0, "a created parent is private: {mode:o}");
    let socket_mode = std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
    assert_eq!(socket_mode, 0o600);
    // An existing parent's mode is left as it is.
    let existing_mode = std::fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777;
    drop(server);
    assert_eq!(std::fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777, existing_mode);
}

#[tokio::test]
async fn dropping_a_server_leaves_a_successors_socket_in_place() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bus.sock");
    let (first, _) = bind(&path, server_config()).await;
    let first = first.unwrap();
    // The path is taken over: the first socket removed, another bound.
    std::fs::remove_file(&path).unwrap();
    let (second, _) = bind(&path, server_config()).await;
    let second = second.unwrap();
    drop(first);
    assert!(path.exists(), "the successor's socket survives the first server's drop");
    drop(second);
    assert!(!path.exists(), "a server removes its own socket");
}

#[tokio::test]
async fn shutdown_ends_live_sessions_and_joins_their_tasks() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bus.sock");
    let (server, public) = bind(&path, server_config()).await;
    let server = Arc::new(server.unwrap());
    let running = Arc::clone(&server);
    let task = tokio::spawn(async move { running.run().await });
    let client = connect(&path, &public, &generate_keypair().unwrap()).await.expect("connects");
    client.send_request(b"live", TEST_TIMEOUT).await.unwrap();
    assert_eq!(server.connection_count(), 1);

    server.cancel_token().cancel();
    tokio::time::timeout(DEADLINE, task).await.expect("joined within the deadline").unwrap().unwrap();
    // Every session ended and released its permit before run returned.
    assert_eq!(server.connection_count(), 0);
    assert!(delivery_ends(&client).await, "the client's delivery ends with its session");
}

#[tokio::test]
async fn a_panicking_connection_task_is_reported_by_run() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bus.sock");
    let keypair = generate_keypair().unwrap();
    let public: [u8; 32] = keypair.public.clone().try_into().unwrap();
    let factory = |_handle: ConnectionHandle| -> ReplyRouter { panic!("router factory failed") };
    let server = Arc::new(IpcServer::bind(&path, keypair, factory, server_config()).await.unwrap());
    let running = Arc::clone(&server);
    let task = tokio::spawn(async move { running.run().await });
    // The dialler completes its handshake; the server's task panics after.
    let _ = tokio::time::timeout(DEADLINE, IpcClient::connect(
        &path, &public, &generate_keypair().unwrap(),
        IpcFixtureConfig::for_test().to_session_config(), handshake_config(),
    )).await;
    let outcome = tokio::time::timeout(DEADLINE, task).await.expect("run ends").unwrap();
    match outcome {
        Err(ServerError::ConnectionTasks { failures }) => {
            assert!(failures.iter().any(|failure| failure.contains("router factory failed")), "{failures:?}");
        }
        other => panic!("expected ConnectionTasks, got {other:?}"),
    }
}

#[tokio::test]
async fn a_restarted_peer_supersedes_its_predecessors_session() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bus.sock");
    let audit = Arc::new(Recorded::default());
    let quota = Quota::superseding(Arc::new(SameUid { clearance: Clearance::TopSecret }), 1);
    let config = server_config()
        .with_admission(Arc::new(quota) as Arc<dyn PeerAdmission>)
        .with_audit(Arc::clone(&audit) as Arc<dyn AdmissionAudit>);
    let (server, public) = bind(&path, config).await;
    let server = Arc::new(server.unwrap());
    let running = Arc::clone(&server);
    let task = tokio::spawn(async move { running.run().await });
    let peer_keys = generate_keypair().unwrap();

    let predecessor = connect(&path, &public, &peer_keys).await.expect("connects");
    predecessor.send_request(b"first", TEST_TIMEOUT).await.unwrap();
    let restarted = connect(&path, &public, &peer_keys).await.expect("connects");
    restarted.send_request(b"second", TEST_TIMEOUT).await.unwrap();

    assert!(delivery_ends(&predecessor).await, "the predecessor's session ends");
    {
        let events = audit.0.lock();
        let admitted: Vec<u64> = events.iter()
            .filter(|event| matches!(event.decision, Decision::Admitted { .. }))
            .map(|event| event.conn_id)
            .collect();
        assert_eq!(admitted.len(), 2);
        let superseded = events.iter().find(|event| event.decision == Decision::Superseded)
            .expect("the supersession is on record");
        assert_eq!(superseded.conn_id, admitted[0]);
    }
    restarted.send_request(b"still", TEST_TIMEOUT).await.unwrap();
    restarted.shutdown().await;
    server.cancel_token().cancel();
    task.await.unwrap().unwrap();
}
