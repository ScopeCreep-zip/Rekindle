//! Inputs a careless or failing application produces, over a real socket:
//! the transport refuses what it cannot carry without harming the session,
//! and one client's failure leaves the listener serving the others.

use rekindle_transport_ipc::v4::client::{RequestReplyError, SendError};
use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
use rekindle_transport_ipc::v4::wire::outbound::SendFrameError;

use super::harness::*;

/// One byte beyond the most a message carries.
const OVERSIZED: usize = rekindle_transport_ipc::v4::wire::constants::MAX_MESSAGE_LEN as usize + 1;

#[tokio::test]
async fn a_message_larger_than_any_message_is_refused_unsent_and_the_session_continues() {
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
    let server = IpcFixture::bind_server(&path, keypair, IpcFixtureConfig::for_test().to_server_config());

    {
        let first = connect(&path, &public, &generate_keypair().unwrap()).await.expect("connects");
        first.send_request(b"from-first", LEVEL, TEST_TIMEOUT).await.expect("delivered");
        // Dropped without a GOODBYE: the process is gone.
    }

    let second = connect(&path, &public, &generate_keypair().unwrap()).await.expect("the listener still accepts");
    second.send_request(b"from-second", LEVEL, TEST_TIMEOUT).await.expect("delivered");

    let payloads: Vec<Vec<u8>> = server.router.requests.lock().iter().map(|request| request.payload.to_vec()).collect();
    assert_eq!(payloads, [b"from-first".to_vec(), b"from-second".to_vec()]);
    second.shutdown().await;
}

/// A peer that writes its own frames, after an honest handshake, and
/// answers a request the listener never sent it: an end of this transport
/// cannot send that (it answers only what it was asked), so the answer is
/// a peer's that does not keep the protocol, and the listener ends the
/// session for it. Its application is told nothing was answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_that_answers_a_request_never_sent_has_its_session_ended() {
    use rekindle_transport_ipc::v4::io::read_task::SessionOutcome;
    use rekindle_transport_ipc::v4::session::handshake::{bind_credentials, dialler_handshake};
    use rekindle_transport_ipc::v4::socket::PeerCredentials;
    use rekindle_transport_ipc::v4::wire::failure::FailureCode;
    use rekindle_transport_ipc::v4::wire::outbound::OutboundFrame;
    use tokio::io::AsyncWriteExt;

    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unasked.sock");
    let keypair = generate_keypair().unwrap();
    let public: [u8; 32] = keypair.public.clone().try_into().unwrap();
    let server = IpcFixture::bind_server(&path, keypair, IpcFixtureConfig::for_test().to_server_config());

    let mut stream = tokio::net::UnixStream::connect(&path).await.expect("connects");
    let (_, prologue) = bind_credentials(&stream, PeerCredentials::local()).expect("credentials bind");
    let session = dialler_handshake(&mut stream, &generate_keypair().unwrap(), &public, handshake_config(), &prologue)
        .await
        .expect("the handshake completes");

    // The listener has sent this peer no delivery: none is numbered one.
    let never_sent = std::num::NonZeroU64::new(1).expect("one is not zero");
    let unasked = session.encoder.encode(OutboundFrame::reply(never_sent, 0, b"unasked"));
    stream.write_all(unasked.wire_bytes()).await.expect("the peer writes its frame");

    eventually("the listener ends the session", || !server.router.session_ends.lock().is_empty()).await;
    {
        let ends = server.router.session_ends.lock();
        assert!(
            matches!(&ends[0].1, SessionOutcome::HandlerFatal { code: FailureCode::DeliveryUnknown, .. }),
            "{:?}",
            ends[0].1
        );
    }
    assert!(server.router.replies.lock().is_empty(), "the application is not given an answer to what it never asked");
    drop(stream);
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
