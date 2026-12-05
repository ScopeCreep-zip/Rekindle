//! Heartbeat tests — connection liveness detection over real sockets.

use std::time::Duration;

use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
use rekindle_transport_ipc::v4::router::ConnectionPhase;
use rekindle_transport_ipc::v4::session::handshake::{bind_credentials, dialler_handshake};
use rekindle_transport_ipc::v4::socket::PeerCredentials;

use super::harness::*;

#[tokio::test]
async fn heartbeat_keeps_connection_alive() {
    let f = connected_pair().await;

    // Two heartbeats answered, whichever end asked: an idle session's
    // only traffic.
    counted(&f.counters, "two heartbeats answered", Duration::from_secs(15), |now| now.heartbeat_pongs_accepted >= 2).await;

    assert!(!f.phase().is_terminal(), "connection must survive 2 heartbeat cycles");

    f.send_request(b"still-alive", TEST_TIMEOUT).await
        .expect("must be able to send after heartbeat");

    let requests = f.router.requests.lock();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].payload, b"still-alive".as_slice());
}

#[tokio::test]
async fn heartbeat_timeout_kills_connection() {
    let f = connected_pair().await;

    // Cancel the server — peer stops responding to PINGs
    f.cancel.cancel();

    // At most three heartbeat rounds (a 1 s interval, a 500 ms answer
    // window), and a margin for a loaded machine.
    let dead = tokio::time::timeout(Duration::from_secs(15), f.closed()).await.is_ok();
    assert!(dead && f.phase().is_terminal(), "a session whose peer is gone ends, got {:?}", f.phase());
}

/// A peer that completes the handshake and then neither reads nor answers,
/// its socket held open so no end of stream races the heartbeat: the
/// listener's application is told the session is degraded before it is
/// told it is dead.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_peer_is_reported_degraded_then_dead() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("silent.sock");
    let keypair = generate_keypair().unwrap();
    let public: [u8; 32] = keypair.public.clone().try_into().unwrap();
    let config = IpcFixtureConfig {
        heartbeat_interval_ms: 200,
        heartbeat_response_timeout_ms: 300,
        heartbeat_miss_limit: 3,
        ..IpcFixtureConfig::for_test()
    };
    let server = IpcFixture::bind_server(&path, keypair, config.to_server_config()).await;

    let mut stream = tokio::net::UnixStream::connect(&path).await.expect("connects");
    let (_, prologue) = bind_credentials(&stream, PeerCredentials::local()).expect("credentials bind");
    dialler_handshake(&mut stream, &generate_keypair().unwrap(), &public, handshake_config(), &prologue)
        .await
        .expect("the handshake completes");

    // From here the peer is silent: no read, no PONG, the socket open. A
    // peer never heard has the setup deadline for its first answer, then
    // the three heartbeat rounds.
    let dead = settles_within(Duration::from_secs(20), || phases(&server.router).contains(&ConnectionPhase::Dead)).await;
    assert!(dead, "{:?}", phases(&server.router));
    let seen = phases(&server.router);
    let degraded = seen.iter().position(|phase| *phase == ConnectionPhase::Degraded);
    let dead = seen.iter().position(|phase| *phase == ConnectionPhase::Dead);
    assert!(matches!((degraded, dead), (Some(degraded), Some(dead)) if degraded < dead), "{seen:?}");
    drop(stream);
}
