use std::time::Duration;

use rekindle_transport_ipc::fixture::Handshake;
use rekindle_transport_ipc::v4::crypto::noise::{generate_keypair, NoiseSuite};
use rekindle_transport_ipc::v4::session::handshake::{HandshakeConfig, HandshakeError};

/// Both ends under one suite establish a session under it, whichever suite
/// it is: the same session, transcript and first secret's keys on both.
#[tokio::test]
async fn every_noise_suite_establishes_a_session_between_ends_that_both_state_it() {
    for suite in NoiseSuite::ALL {
        let config = || HandshakeConfig::default().with_noise(suite);
        let (d, l) = Handshake::new(config(), config()).run().await.established();
        assert_eq!(d.session_id, l.session_id, "{suite:?}");
        assert_eq!(d.handshake_hash, l.handshake_hash, "{suite:?}");
        assert_eq!(d.agreed_aead, l.agreed_aead, "{suite:?}");
        assert_eq!(super::all_keys(&d.keys), super::all_keys(&l.keys), "{suite:?}");
    }
}

/// Ends under different suites establish nothing: the listener refuses
/// msg1, which it cannot open, and answers nothing.
#[tokio::test]
async fn a_dialler_under_another_noise_suite_is_refused_at_msg1_and_never_established() {
    for listening in NoiseSuite::ALL {
        for dialling in NoiseSuite::ALL {
            if dialling == listening {
                continue;
            }
            let (d, l) = Handshake::new(
                HandshakeConfig::default().with_noise(dialling),
                HandshakeConfig::default().with_noise(listening),
            )
            .run()
            .await
            .answered();
            assert!(
                matches!(l, Err(HandshakeError::Noise { step: "msg1 read", .. })),
                "{dialling:?} to {listening:?}: {l:?}"
            );
            assert!(
                matches!(&d, Err(HandshakeError::Substrate(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof),
                "{dialling:?} to {listening:?}: {d:?}"
            );
        }
    }
}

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
