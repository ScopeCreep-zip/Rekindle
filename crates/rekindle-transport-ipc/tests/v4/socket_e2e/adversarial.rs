//! Inputs a careless or failing application produces, over a real socket:
//! the transport refuses what it cannot carry without harming the session,
//! and one client's failure leaves the listener serving the others.

use rekindle_transport_ipc::v4::client::{RequestReplyError, SendError};
use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
use rekindle_transport_ipc::v4::wire::outbound::SendFrameError;

use super::harness::*;

/// 128 KiB, beyond the Control lane's 64 KiB body.
const OVERSIZED: usize = 128 * 1024;

#[tokio::test]
async fn a_request_too_large_for_its_lane_is_refused_unsent_and_the_session_continues() {
    let f = connected_pair().await;
    let oversized = vec![0xEE; OVERSIZED];

    let sent = f.send_request(&oversized, TEST_TIMEOUT).await;
    assert!(matches!(&sent, Err(SendError::NotQueued(SendFrameError::TooLarge { .. }))), "{sent:?}");
    let replied = f.request_reply(&oversized, TEST_TIMEOUT).await;
    assert!(matches!(&replied, Err(RequestReplyError::NotQueued(SendFrameError::TooLarge { .. }))), "{replied:?}");
    assert!(f.send_notify(&oversized).await.is_err());

    // Nothing of it reached the peer, and the session is as it was.
    let reply = f.request_reply(b"small", TEST_TIMEOUT).await.expect("the session is unaffected");
    assert_eq!(reply.payload, &b"small"[..]);
    assert_eq!(f.router.requests.lock().len(), 1);
    assert!(f.router.notifications.lock().is_empty());
    assert!(!f.phase().is_terminal());
}

#[tokio::test]
async fn a_client_that_vanishes_leaves_the_listener_serving_others() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vanish.sock");
    let keypair = generate_keypair().unwrap();
    let public: [u8; 32] = keypair.public.clone().try_into().unwrap();
    let server = IpcFixture::bind_server(&path, keypair, IpcFixtureConfig::for_test().to_server_config()).await;

    {
        let first = connect(&path, &public, &generate_keypair().unwrap()).await.expect("connects");
        first.send_request(b"from-first", TEST_TIMEOUT).await.expect("delivered");
        // Dropped without a GOODBYE: the process is gone.
    }

    let second = connect(&path, &public, &generate_keypair().unwrap()).await.expect("the listener still accepts");
    second.send_request(b"from-second", TEST_TIMEOUT).await.expect("delivered");

    let payloads: Vec<Vec<u8>> = server.router.requests.lock().iter().map(|request| request.payload.to_vec()).collect();
    assert_eq!(payloads, [b"from-first".to_vec(), b"from-second".to_vec()]);
    second.shutdown().await;
}

#[tokio::test]
async fn payloads_of_every_size_around_the_cipher_block_arrive_intact() {
    let f = connected_pair().await;
    let sizes = [0, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 255, 256, 1023, 1024, 4096];
    for size in sizes {
        let payload: Vec<u8> = payload(size);
        let reply = f.request_reply(&payload, TEST_TIMEOUT).await.unwrap_or_else(|error| panic!("size {size}: {error}"));
        assert_eq!(reply.payload, payload, "size {size} echoed intact");
    }
    let delivered: Vec<usize> = f.router.requests.lock().iter().map(|request| request.payload.len()).collect();
    assert_eq!(delivered, sizes);
}
