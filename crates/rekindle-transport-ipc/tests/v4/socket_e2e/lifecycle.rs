//! Connection lifecycle tests — graceful shutdown, crash detection,
//! multi-client independence, max_connections enforcement.

use std::time::Duration;

use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
use rekindle_transport_ipc::v4::router::ConnectionPhase;

use super::harness::*;

#[tokio::test]
async fn graceful_shutdown() {
    let mut f = connected_pair().await;

    f.send_request(b"pre-shutdown", TEST_TIMEOUT).await
        .expect("pre-shutdown request must succeed");

    f.take_client().shutdown().await;

    assert!(reached(&f.router, ConnectionPhase::Closed).await, "{:?}", phases(&f.router));
    assert_eq!(phases(&f.router).last(), Some(&ConnectionPhase::Closed), "a GOODBYE ends as Closed, not Dead");
}

#[tokio::test]
async fn connection_lost_on_client_drop() {
    let mut f = connected_pair().await;

    f.send_request(b"before-drop", TEST_TIMEOUT).await
        .expect("request must succeed before drop");

    drop(f.take_client());

    let ended = settles(|| {
        matches!(phases(&f.router).last(), Some(ConnectionPhase::Dead | ConnectionPhase::Closed))
    })
    .await;
    assert!(ended, "a vanished client ends its session as Dead or Closed: {:?}", phases(&f.router));
}

#[tokio::test]
async fn multiple_clients_independent() {
    let tempdir = tempfile::tempdir().unwrap();
    let socket_path = tempdir.path().join("multi.sock");

    let server_keypair = generate_keypair().unwrap();
    let server_pub: [u8; 32] = server_keypair.public.clone().try_into().unwrap();

    let server = IpcFixture::bind_server(
        &socket_path,
        server_keypair,
        IpcFixtureConfig::for_test().to_server_config(),
    ).await;

    let mut clients = Vec::new();
    for _ in 0..3 {
        let kp = generate_keypair().unwrap();
        clients.push(connect(&socket_path, &server_pub, &kp).await.expect("client connect must succeed"));
    }

    for (i, client) in clients.iter().enumerate() {
        client.send_request(&[i as u8; 16], TEST_TIMEOUT).await
            .unwrap_or_else(|e| panic!("client {i} request failed: {e:?}"));
    }

    let requests = server.router.requests.lock();
    assert_eq!(requests.len(), 3, "all 3 client requests must arrive");

    let payloads: Vec<&[u8]> = requests.iter().map(|r| &r.payload[..]).collect();
    assert!(payloads.contains(&&[0u8; 16][..]));
    assert!(payloads.contains(&&[1u8; 16][..]));
    assert!(payloads.contains(&&[2u8; 16][..]));
    drop(requests);

    for client in clients {
        client.shutdown().await;
    }
}

#[tokio::test]
async fn max_connections_enforced() {
    let tempdir = tempfile::tempdir().unwrap();
    let socket_path = tempdir.path().join("maxconn.sock");

    let server_keypair = generate_keypair().unwrap();
    let server_pub: [u8; 32] = server_keypair.public.clone().try_into().unwrap();

    let config = IpcFixtureConfig {
        max_connections: Some(2),
        ..IpcFixtureConfig::for_test()
    };

    let server = IpcFixture::bind_server(&socket_path, server_keypair, config.to_server_config()).await;

    let kp1 = generate_keypair().unwrap();
    let kp2 = generate_keypair().unwrap();
    let client1 = connect(&socket_path, &server_pub, &kp1).await.expect("client 1 must connect");
    let client2 = connect(&socket_path, &server_pub, &kp2).await.expect("client 2 must connect");

    client1.send_request(b"c1", Duration::from_secs(2)).await.expect("c1 request");
    client2.send_request(b"c2", Duration::from_secs(2)).await.expect("c2 request");

    // Third client must be blocked by semaphore
    let kp3 = generate_keypair().unwrap();
    let connect_3 = tokio::time::timeout(
        Duration::from_millis(500),
        connect(&socket_path, &server_pub, &kp3),
    ).await;

    assert!(connect_3.is_err(), "3rd client must be blocked when max_connections=2");

    // Free a slot: the third client's dial waits for it.
    client1.shutdown().await;
    let client3 = connect(&socket_path, &server_pub, &kp3).await.expect("client 3 must connect after slot freed");
    client3.send_request(b"c3", Duration::from_secs(2)).await.expect("c3 request");

    let requests = server.router.requests.lock();
    assert_eq!(requests.len(), 3, "c1, c2, c3 requests must all arrive");
    let payloads: Vec<&[u8]> = requests.iter().map(|r| &r.payload[..]).collect();
    assert!(payloads.contains(&b"c1".as_slice()));
    assert!(payloads.contains(&b"c2".as_slice()));
    assert!(payloads.contains(&b"c3".as_slice()));
    drop(requests);

    client2.shutdown().await;
    client3.shutdown().await;
}
