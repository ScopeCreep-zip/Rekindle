use std::time::Duration;

use rekindle_transport_ipc::fixture::Handshake;
use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
use rekindle_transport_ipc::v4::session::handshake::{HandshakeConfig, HandshakeError};

#[tokio::test]
async fn a_dialler_dialling_another_key_is_refused_at_msg1_and_never_established() {
    let other = generate_keypair().unwrap();
    let (d, l) = Handshake::new(HandshakeConfig::default(), HandshakeConfig::default())
        .dialling(other.public.clone())
        .run()
        .await
        .answered();
    // msg1 is encrypted to a key the listener does not hold.
    assert!(matches!(l, Err(HandshakeError::Noise { step: "msg1 read", .. })), "{l:?}");
    // The listener answers nothing; the dialler meets the closed stream.
    assert!(matches!(&d, Err(HandshakeError::Substrate(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof), "{d:?}");
}

#[tokio::test]
async fn a_silent_listener_leaves_the_dialler_at_its_deadline() {
    let sides = Handshake::unanswered(HandshakeConfig::default())
        .deadline(Duration::from_millis(50))
        .run()
        .await;
    assert!(matches!(sides.dialler, Err(HandshakeError::Timeout)), "{:?}", sides.dialler);
    assert!(sides.listener.is_none());
}
