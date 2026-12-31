use rekindle_ipc::transport::connect;
use rekindle_ipc::IpcError;

use super::DaemonClient;
use crate::ClientError;

/// A daemon that was killed leaves its socket file. That is no daemon, so a
/// frontend starts one rather than trying the file again and again.
#[tokio::test]
async fn a_socket_nobody_serves_is_no_running_daemon() {
    let dir = tempfile::tempdir().expect("a folder");
    let socket = dir.path().join("daemon.sock");
    drop(std::os::unix::net::UnixListener::bind(&socket).expect("a socket"));
    assert!(socket.exists(), "the file outlives who served it");
    let refused = connect(&socket).await.expect_err("nobody serves it");
    assert!(matches!(
        DaemonClient::not_connected(refused, socket.clone()),
        ClientError::NotRunning { socket: at } if at == socket
    ));

    let absent = dir.path().join("absent.sock");
    let missing = connect(&absent).await.expect_err("there is none");
    assert!(matches!(
        DaemonClient::not_connected(missing, absent),
        ClientError::NotRunning { .. }
    ));
}

/// A daemon that is there and does not answer rightly is not taken for one
/// that is not: starting a second would not help.
#[test]
fn a_daemon_that_answers_wrongly_is_running() {
    let socket = std::path::PathBuf::from("daemon.sock");
    let slow = IpcError::HandshakeTimeout { timeout_ms: 1 };
    assert!(matches!(
        DaemonClient::not_connected(slow, socket),
        ClientError::Connect(_)
    ));
}
