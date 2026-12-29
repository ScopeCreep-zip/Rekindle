use std::sync::Arc;
use std::time::Duration;

use rekindle_ipc::message::fresh_id;
use rekindle_ipc::server::DAEMON_AGENT_NAME;
use rekindle_ipc::{
    generate_keypair, AgentType, BusClient, BusServer, ClearanceRegistry, IpcRequest, NodeClock,
    SecurityLevel,
};
use tokio::sync::RwLock;

use super::DaemonClient;
use crate::ClientError;

#[tokio::test]
async fn a_dropped_bus_connection_fails_an_outstanding_request() {
    let wait = Duration::from_secs(3);
    let name = format!("rk-{}", fresh_id().simple());
    #[cfg(unix)]
    let dir = std::env::temp_dir().join(&name);
    #[cfg(unix)]
    let socket = dir.join("bus.sock");
    #[cfg(windows)]
    let socket = std::path::PathBuf::from(format!(r"\\.\pipe\{name}"));
    let server_key = generate_keypair().unwrap();
    let server_public = server_key.public().try_into().unwrap();
    let daemon_key = generate_keypair().unwrap();
    let client_key = generate_keypair().unwrap();
    let mut registry = ClearanceRegistry::new();
    registry.register(
        DAEMON_AGENT_NAME.to_owned(),
        daemon_key.public().try_into().unwrap(),
        SecurityLevel::Internal,
        AgentType::System,
        vec![],
    );
    let server = Arc::new(
        BusServer::bind(
            &socket,
            server_key.into_inner(),
            Arc::new(RwLock::new(registry)),
            Arc::new(NodeClock::new(
                rekindle_types::epoch::Epoch::restored(1),
                Arc::new(rekindle_utils::SystemClock),
            )),
        )
        .unwrap(),
    );
    let listener = Arc::clone(&server);
    let accepting = tokio::spawn(async move { listener.run().await.unwrap() });
    let mut daemon = BusClient::connect(fresh_id(), &socket, &server_public, daemon_key.as_inner())
        .await
        .unwrap();
    let client = DaemonClient::from_bus(
        BusClient::connect(fresh_id(), &socket, &server_public, client_key.as_inner())
            .await
            .unwrap(),
    );

    let request = tokio::spawn(async move {
        client
            .request(IpcRequest::from(rekindle_ipc::protocol::node::Status))
            .await
    });
    let received = tokio::time::timeout(wait, daemon.recv_bus_message())
        .await
        .expect("daemon received the outstanding request")
        .expect("daemon connected")
        .expect("request decoded");
    drop(received);
    daemon.shutdown().await;
    server.shutdown(wait).await;
    accepting.await.unwrap();
    drop(server);
    #[cfg(unix)]
    std::fs::remove_dir(dir).unwrap();

    let error = tokio::time::timeout(Duration::from_secs(1), request)
        .await
        .expect("a disconnect wakes the caller without waiting for its request timeout")
        .unwrap()
        .expect_err("the disconnected request fails");
    assert!(matches!(
        error,
        ClientError::ConnectionLost { request: "Status" }
    ));
    assert_eq!(
        error.to_string(),
        "daemon connection lost while waiting for Status"
    );
}
