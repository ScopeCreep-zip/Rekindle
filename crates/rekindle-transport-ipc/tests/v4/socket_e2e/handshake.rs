//! The handshake over a real socket, as a dialler's application sees it.

use rekindle_transport_ipc::v4::client::ClientError;
use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;

use super::harness::*;

#[tokio::test]
async fn a_handshake_establishes_a_session_and_delivers_nothing() {
    let f = connected_pair().await;
    assert!(!f.session_id().is_nil());
    assert!(f.router.requests.lock().is_empty(), "a handshake alone delivers nothing");
}

#[tokio::test]
async fn a_dialler_holding_the_wrong_listener_key_is_refused_and_delivers_nothing() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wrong-key.sock");
    let server = IpcFixture::bind_server(&path, generate_keypair().unwrap(), IpcFixtureConfig::for_test().to_server_config());

    let another: [u8; 32] = generate_keypair().unwrap().public.as_slice().try_into().unwrap();
    let dialled = connect(&path, &another, &generate_keypair().unwrap()).await;

    assert!(matches!(&dialled, Err(ClientError::Handshake(_))), "{:?}", dialled.err());
    assert!(server.router.requests.lock().is_empty());
    assert!(server.router.state_changes.lock().is_empty(), "no session began");
}
