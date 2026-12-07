//! Pressure tests: sustained concurrent workloads of every kind the
//! transport carries (requests, transfers, streamed frames, rotations)
//! running together on one session.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rekindle_transport_ipc::v4::router::ConnectionPhase;

use super::harness::*;

/// Sustained control plane under bulk transfer load: transfers and
/// requests on one session at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn control_plane_under_bulk_pressure() {
    let f = connected_pair().await;

    // One buffer, shared by the five transfers.
    let data = bytes::Bytes::from(vec![0xEE; 4 * 1024 * 1024]);

    // Launch bulk transfer in background
    let bulk_handle = {
        let bulk_sender = f.bulk_sender();
        let clearance = f.agreed_clearance();
        tokio::spawn(async move {
            for i in 0..5u8 {
                bulk_sender.send(i, uuid::Uuid::now_v7(), data.clone(), clearance).await
                    .unwrap_or_else(|e| panic!("bulk {i} failed: {e:?}"));
            }
        })
    };

    // Concurrently send control plane requests, while the application
    // takes the transfers: a sender sends on as its receiver reads.
    let requests = async {
        for i in 0..100u32 {
            f.send_request(&i.to_le_bytes(), TEST_TIMEOUT).await
                .unwrap_or_else(|e| panic!("request {i} failed during bulk pressure: {e:?}"));
        }
    };
    let transfers = async {
        for i in 0..5u8 {
            let (_, content) = tokio::time::timeout(Duration::from_secs(30), f.recv_bulk())
                .await
                .unwrap_or_else(|_| panic!("transfer {i} not received"))
                .expect("the session is live");
            assert_eq!(content.expect("the transfer completes").len(), 4 * 1024 * 1024);
        }
    };
    tokio::join!(requests, transfers);

    bulk_handle.await.expect("bulk task must not panic");

    let requests = f.router.requests.lock();
    assert_eq!(requests.len(), 100, "all 100 control requests must arrive under bulk pressure");
}

/// Bulk encryption runs on its own pool: a thread of the host keeps its
/// 10 ms cadence while transfers saturate the session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_host_stays_responsive_while_transfers_saturate_the_session() {
    const STALL: Duration = Duration::from_millis(500);
    let f = connected_pair().await;
    let data = payload(4 * 1024 * 1024);

    let done = Arc::new(AtomicBool::new(false));
    let watchdog = std::thread::spawn({
        let done = Arc::clone(&done);
        move || {
            let mut longest = Duration::ZERO;
            let mut last = Instant::now();
            while !done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
                let now = Instant::now();
                longest = longest.max(now.duration_since(last));
                last = now;
            }
            longest
        }
    });
    for i in 0..10 {
        f.send_bulk(0, &data, Duration::from_secs(30)).await.unwrap_or_else(|error| panic!("transfer {i}: {error}"));
    }
    done.store(true, Ordering::Relaxed);
    let longest = watchdog.join().expect("the watchdog ran");

    assert!(longest < STALL, "a host thread waited {longest:?} for the processor");
}

/// With a 200 ms heartbeat and a 200 ms answer window, transfers that
/// saturate the session do not starve the heartbeat into a false timeout.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tight_heartbeat_survives_transfers_that_saturate_the_session() {
    let config = IpcFixtureConfig {
        heartbeat_interval_ms: 200,
        heartbeat_miss_limit: 3,
        heartbeat_response_timeout_ms: 200,
        ..IpcFixtureConfig::for_test()
    };
    let f = connected_pair_with_config(config).await;
    let data = payload(4 * 1024 * 1024);

    for i in 0..10 {
        f.send_bulk(0, &data, Duration::from_secs(30)).await.unwrap_or_else(|error| panic!("transfer {i}: {error}"));
    }

    f.send_request(b"alive", TEST_TIMEOUT).await.expect("the session outlived the transfers");
    assert!(!phases(&f.router).contains(&ConnectionPhase::Dead), "{:?}", phases(&f.router));
}

/// Requests are answered while a large transfer is in flight on the same
/// session: the Control lane is not queued behind the Data lane.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requests_are_answered_while_a_transfer_is_in_flight() {
    let f = connected_pair().await;
    let bulk = payload(8 * 1024 * 1024);

    let (transfer, ()) = tokio::join!(f.send_bulk(0, &bulk, Duration::from_secs(30)), async {
        for i in 0..20u8 {
            let reply = f.request_reply(&[i], TEST_TIMEOUT).await.unwrap_or_else(|error| panic!("request {i}: {error}"));
            assert_eq!(reply.payload, &[i][..]);
        }
    });
    assert_eq!(transfer.expect("acknowledged").bytes_transferred, bulk.len() as u64);
}

/// A key rotation begun once a transfer of several chunks is under way:
/// the rotation is initiated after the receiver has been delivered the
/// transfer's first chunk, and both complete. Which of the later chunks
/// are sealed under which epoch is the machine's to decide; each is
/// opened under the epoch its envelope names, and the content arrives
/// whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_begun_during_a_transfer_completes_with_it() {
    init_tracing();
    let f = connected_pair().await;
    // Three chunks: a chunk carries at most 16 MiB.
    let data = payload(40 * 1024 * 1024);

    let (transfer, rotation) = tokio::join!(f.send_bulk(0, &data, Duration::from_secs(60)), async {
        eventually("the transfer's first chunk is delivered", || !f.router.bulk_chunks.lock().is_empty()).await;
        f.rotate_keys().await
    });
    rotation.expect("a rotation begun during a transfer completes");
    assert_eq!(transfer.expect("the transfer completes across the rotation").bytes_transferred, data.len() as u64);

    // The application is told the transfer completed after it has been
    // given every chunk, in index order: what it was given, in the order
    // it was given it, is the content.
    transfers_completed(&f.router, 1).await;
    {
        let chunks = f.router.bulk_chunks.lock();
        let indexes: Vec<u32> = chunks.iter().map(|chunk| chunk.chunk_index).collect();
        assert_eq!(indexes, [0, 1, 2], "every chunk, once, in index order, before the completion");
        let content: Vec<u8> = chunks.iter().flat_map(|chunk| chunk.data.iter().copied()).collect();
        assert!(content == data, "the content arrives whole across the rotation");
    }
    f.send_request(b"post-rotation-bulk-alive", TEST_TIMEOUT).await.expect("requests are carried after both");
}

/// A peer that completes the handshake and then reads nothing, its socket
/// held open: what this end sends fills the socket, then the Control
/// lane's channel to the write task, and the lane's wait for room ends at
/// its deadline. The application is told the session ended for that, on
/// that lane.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_whose_peer_stops_reading_ends_as_stalled_on_the_lane_that_waited() {
    use rekindle_transport_ipc::v4::client::IpcClient;
    use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
    use rekindle_transport_ipc::v4::io::read_task::SessionOutcome;
    use rekindle_transport_ipc::v4::session::admission::{PeerPair, SameUid};
    use rekindle_transport_ipc::v4::session::handshake::{bind_credentials, listener_handshake, HandshakeConfig};
    use rekindle_transport_ipc::v4::socket::PeerCredentials;
    use rekindle_transport_ipc::v4::wire::capability::CapabilityBits;
    use rekindle_transport_ipc::v4::wire::clearance::Clearance;
    use rekindle_transport_ipc::v4::wire::lane::Lane;

    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deaf.sock");
    let listener = tokio::net::UnixListener::bind(&path).expect("the peer binds");
    let keypair = generate_keypair().unwrap();
    let public: [u8; 32] = keypair.public.clone().try_into().unwrap();

    let deaf = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("the peer accepts");
        let local = PeerCredentials::local();
        let (remote, prologue) = bind_credentials(&stream, local).expect("credentials bind");
        // Without shared-memory streaming: the dialler waits for nothing
        // of the peer's after the handshake.
        let config = HandshakeConfig::new(CapabilityBits::MANDATORY_V1, Clearance::Internal);
        let admit = SameUid { clearance: Clearance::Internal };
        listener_handshake(&mut stream, &keypair, config, &admit, PeerPair { local, remote }, &prologue)
            .await
            .expect("the handshake completes");
        stream
    });

    let mut session = IpcFixtureConfig::for_test().to_session_config();
    session.deadlines.send_stall = Duration::from_millis(200);
    let client = IpcClient::connect(&path, &public, &generate_keypair().unwrap(), session, handshake_config())
        .await
        .expect("the dialler connects");
    let _held_open = deaf.await.expect("the peer's handshake ran");

    // Sent until the session takes no more.
    let notify = vec![0x5A; 32 * 1024];
    let flood = async { while client.send_notify(&notify, LEVEL).await.is_ok() {} };
    let ended = async {
        tokio::select! {
            biased;
            outcome = client.closed() => outcome,
            () = flood => client.closed().await,
        }
    };
    let outcome = tokio::time::timeout(Duration::from_secs(10), ended).await.expect("the session ends");
    assert!(
        matches!(outcome, SessionOutcome::SendStalled { lane: Lane::Control }),
        "ended for the stall on the lane that waited: {outcome:?}",
    );
}

/// Multiple clients sending bulk transfers simultaneously.
/// Simulates multi-device workspace sync.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn multi_client_concurrent_bulk() {
    let f = connected_pair().await;

    // Connect additional clients
    let client2 = f.connect_additional_client().await;
    let client3 = f.connect_additional_client().await;

    let payload = bytes::Bytes::from(vec![0xAA; 512 * 1024]);

    let (r1, r2, r3) = tokio::join!(
        f.send_bulk(0, &payload, Duration::from_secs(15)),
        client2.send_bulk(0, uuid::Uuid::now_v7(), payload.clone(), Duration::from_secs(15)),
        client3.send_bulk(0, uuid::Uuid::now_v7(), payload.clone(), Duration::from_secs(15)),
    );

    assert!(r1.is_ok(), "client 1 bulk must succeed: {r1:?}");
    assert!(r2.is_ok(), "client 2 bulk must succeed: {r2:?}");
    assert!(r3.is_ok(), "client 3 bulk must succeed: {r3:?}");

    transfers_completed(&f.router, 3).await;
    assert_eq!(f.router.bulk_completes.lock().len(), 3, "all 3 client bulk transfers must complete");

    client2.shutdown().await;
    client3.shutdown().await;
}

/// Sustained mixed workload: streamed frames, bulk transfers, requests
/// and a key rotation on one session.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_mixed_workload() {
    init_tracing();
    let f = connected_pair().await;

    let Some(sender) = f.streaming_sender() else {
        tracing::warn!("SHARED_ARENA not negotiated: nothing is shown");
        return;
    };

    let frame_data = payload(128 * 1024);
    let bulk_data = bytes::Bytes::from(vec![0xBB; 1024 * 1024]);

    // Streaming task: 60 frames, each waiting for a slot the dialler has
    // returned when all are held.
    let streaming = {
        let sender = sender.clone();
        let data = frame_data.clone();
        tokio::spawn(async move {
            let mut sent = 0u32;
            for _ in 0..60 {
                let result = sender.send_frame_when_free(&data).await;
                assert!(
                    matches!(result, Ok(rekindle_transport_ipc::v4::streaming::send::StreamingSendResult::SentViaArena(_))),
                    "a frame of the arena's tier goes to the arena: {result:?}",
                );
                sent += 1;
            }
            sent
        })
    };

    // Bulk task — 2 transfers
    let bulk = tokio::spawn({
        let bulk_sender = f.bulk_sender();
        let clearance = f.agreed_clearance();
        async move {
            for i in 0..2u8 {
                bulk_sender.send(i, uuid::Uuid::now_v7(), bulk_data.clone(), clearance).await
                    .unwrap_or_else(|e| panic!("bulk {i} failed: {e:?}"));
            }
        }
    });

    // Control plane — 50 requests
    for i in 0..50u32 {
        f.send_request(&i.to_le_bytes(), TEST_TIMEOUT).await
            .unwrap_or_else(|e| panic!("request {i} failed: {e:?}"));
    }

    // Key rotation mid-workload
    f.rotate_keys().await
        .expect("rotation during mixed workload must succeed");

    // More control plane after rotation
    for i in 50..100u32 {
        f.send_request(&i.to_le_bytes(), TEST_TIMEOUT).await
            .unwrap_or_else(|e| panic!("post-rotation request {i} failed: {e:?}"));
    }

    let streaming_sent = streaming.await.expect("streaming task must complete");
    bulk.await.expect("bulk task must complete");

    // Verify all paths delivered
    assert_eq!(f.router.requests.lock().len(), 100, "all 100 requests must arrive under mixed load");

    // The server sent them: it hears the client's STREAM_ACKs, each some
    // time after its transfer was dispatched.
    eventually("both bulk transfers acknowledged", || f.router.bulk_acknowledgements.lock().len() == 2).await;

    // The listener streamed them: the dialler's application receives each.
    let streamed = usize::try_from(streaming_sent).expect("a frame count");
    let received = arena_writes(&f, streamed, Duration::from_secs(5)).await;
    assert_eq!(received.len(), streamed, "every streamed frame is delivered under mixed load");
    assert!(received.iter().all(|data| *data == frame_data));

    // Connection must be alive after the full workload
    assert!(
        !f.phase().is_terminal(),
        "connection must survive full mixed workload"
    );
}
