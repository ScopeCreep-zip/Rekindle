//! Bulk transfer pipeline tests — forces the complete
//! STREAM_OPEN → rayon encrypt → STREAM_PAYLOAD → reassembler →
//! content hash verify → STREAM_FIN → STREAM_ACK cycle over a real socket.

use std::time::Duration;

use super::harness::*;

#[tokio::test]
async fn small_bulk_single_chunk() {
    let f = connected_pair().await;

    let payload = vec![0xAA; 1024];
    let result = f.send_bulk(0, &payload, TEST_TIMEOUT).await;

    assert!(result.is_ok(), "small bulk must succeed: {result:?}");
    let delivered = result.unwrap();
    assert_eq!(delivered.bytes_transferred, 1024);

    transfers_completed(&f.router, 1).await;
    let completes = f.router.bulk_completes.lock();
    assert_eq!(completes.len(), 1);
    assert_eq!(completes[0].total_bytes, 1024);
}

#[tokio::test]
async fn multi_chunk_bulk_16mib() {
    let f = connected_pair().await;

    let payload = vec![0xBB; 16 * 1024 * 1024];
    let result = f.send_bulk(0, &payload, Duration::from_secs(30)).await;

    assert!(result.is_ok(), "16 MiB bulk must succeed: {result:?}");
    let delivered = result.unwrap();
    assert_eq!(delivered.bytes_transferred, payload.len() as u64);
    assert!(delivered.chunks >= 2, "16 MiB must produce multiple chunks");

    transfers_completed(&f.router, 1).await;
    let completes = f.router.bulk_completes.lock();
    assert_eq!(completes.len(), 1);
    assert_eq!(completes[0].total_bytes, payload.len() as u64);
}

#[tokio::test]
async fn multi_chunk_bulk_48mib() {
    let f = connected_pair().await;

    let payload = vec![0xFE; 48 * 1024 * 1024];
    let result = f.send_bulk(0, &payload, Duration::from_secs(60)).await;

    assert!(result.is_ok(), "48 MiB bulk must succeed: {result:?}");
    let delivered = result.unwrap();
    assert_eq!(delivered.bytes_transferred, payload.len() as u64);
    assert!(delivered.chunks >= 3, "48 MiB must produce at least 3 chunks");

    transfers_completed(&f.router, 1).await;
    let completes = f.router.bulk_completes.lock();
    assert_eq!(completes.len(), 1);
}

#[tokio::test]
async fn concurrent_bulk_on_different_streams() {
    let f = connected_pair().await;

    let payload_a = vec![0xAA; 2 * 1024 * 1024];
    let payload_b = vec![0xBB; 2 * 1024 * 1024];

    let (ra, rb) = tokio::join!(
        f.send_bulk(0, &payload_a, Duration::from_secs(15)),
        f.send_bulk(1, &payload_b, Duration::from_secs(15)),
    );

    assert!(ra.is_ok(), "stream 0 must succeed: {ra:?}");
    assert!(rb.is_ok(), "stream 1 must succeed: {rb:?}");

    transfers_completed(&f.router, 2).await;
    let completes = f.router.bulk_completes.lock();
    assert_eq!(completes.len(), 2, "both streams must complete");
}

#[tokio::test]
async fn bulk_then_request_still_works() {
    let f = connected_pair().await;

    let payload = vec![0xCC; 1024 * 1024];
    f.send_bulk(0, &payload, Duration::from_secs(10)).await
        .expect("bulk must succeed");

    f.send_request(b"post-bulk-ping", TEST_TIMEOUT).await
        .expect("request after bulk must succeed");

    let requests = f.router.requests.lock();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].payload, b"post-bulk-ping".as_slice());
}

#[tokio::test]
async fn bulk_recv_delivers_data_to_client() {
    let f = connected_pair().await;

    // Server sends bulk to client via the connection handle's BulkSender
    let bulk_sender = f.bulk_sender();
    let payload = bytes::Bytes::from(vec![0xDD; 64 * 1024]);
    let clearance = f.agreed_clearance();

    let chunk_count = bulk_sender.send(0, uuid::Uuid::now_v7(), payload.clone(), clearance).await
        .expect("server bulk send must succeed");
    assert!(chunk_count >= 1);

    // Client receives the bulk data
    let received = tokio::time::timeout(
        Duration::from_secs(10),
        f.recv_bulk(),
    ).await.expect("recv_bulk must not timeout");

    let (stream_id, data) = received.expect("client must receive bulk data");
    assert_eq!(stream_id, 0);
    assert_eq!(data.expect("the transfer completes"), payload);
}

/// An inbound transfer on stream N and an outbound one on stream N are
/// separate: each side's completion reaches its own waiter.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_stream_number_carries_one_transfer_each_way() {
    let f = connected_pair().await;
    let to_client = vec![0x11; 256 * 1024];
    let to_server = vec![0x22; 256 * 1024];
    let bulk_sender = f.bulk_sender();
    let clearance = f.agreed_clearance();

    let (sent_by_server, sent_by_client, received) = tokio::join!(
        bulk_sender.send(3, uuid::Uuid::now_v7(), to_client.clone().into(), clearance),
        f.send_bulk(3, &to_server, Duration::from_secs(10)),
        tokio::time::timeout(Duration::from_secs(10), f.recv_bulk()),
    );
    sent_by_server.expect("server send dispatched");
    let delivered = sent_by_client.expect("the client's transfer is acknowledged");
    assert_eq!(delivered.bytes_transferred, to_server.len() as u64);
    let (stream_id, data) = received.expect("receive in time").expect("a transfer arrives");
    assert_eq!((stream_id, data.expect("it completes")), (3, to_client));
    transfers_completed(&f.router, 1).await;
    assert_eq!(f.router.bulk_completes.lock().len(), 1, "the server received one transfer");
}

#[tokio::test]
async fn bulk_cancel_and_reuse_stream_id() {
    let f = connected_pair().await;

    let payload = vec![0xDD; 2048];
    f.send_bulk(5, &payload, TEST_TIMEOUT).await
        .expect("initial transfer must succeed");

    f.cancel_bulk(5).await;

    let payload2 = vec![0xEE; 1024];
    let result = f.send_bulk(5, &payload2, TEST_TIMEOUT).await;
    assert!(result.is_ok(), "recycled stream_id must succeed: {result:?}");
}

/// One chunk, but large enough for the receiver's bulk decrypt path.
#[tokio::test]
async fn a_single_chunk_above_the_bulk_decrypt_threshold_completes() {
    let f = connected_pair().await;
    let data = payload(100 * 1024);

    let delivered = f.send_bulk(0, &data, TEST_TIMEOUT).await.expect("acknowledged");
    assert_eq!((delivered.bytes_transferred, delivered.chunks), (data.len() as u64, 1));

    transfers_completed(&f.router, 1).await;
    let completes = f.router.bulk_completes.lock();
    assert_eq!(completes.len(), 1);
    assert_eq!((completes[0].total_bytes, completes[0].total_chunks), (data.len() as u64, 1));
}

/// A stream number is free again as soon as its transfer ends, in each
/// direction.
#[tokio::test]
async fn a_stream_number_is_reused_by_successive_transfers_each_way() {
    let f = connected_pair().await;
    let sender = f.bulk_sender();
    let clearance = f.agreed_clearance();

    for round in 0..10u8 {
        let to_server = vec![round; 1024];
        f.send_bulk(0, &to_server, TEST_TIMEOUT).await.unwrap_or_else(|error| panic!("to server, round {round}: {error}"));

        let to_client = vec![round ^ 0xFF; 1024];
        sender.send(0, uuid::Uuid::now_v7(), to_client.clone().into(), clearance).await
            .unwrap_or_else(|error| panic!("to client, round {round}: {error:?}"));
        let (stream_id, received) = tokio::time::timeout(TEST_TIMEOUT, f.recv_bulk())
            .await
            .unwrap_or_else(|_| panic!("round {round}: nothing received"))
            .expect("the session is live");
        assert_eq!((stream_id, received.expect("it completes")), (0, to_client), "round {round}");
    }

    transfers_completed(&f.router, 10).await;
    let completes = f.router.bulk_completes.lock();
    assert_eq!(completes.len(), 10);
    assert!(completes.iter().all(|complete| complete.stream_id == 0 && complete.total_bytes == 1024));
}

/// Transfers in flight together share the encrypt pool and the wire; each
/// completes as itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_transfers_each_complete_with_their_own_bytes() {
    let f = connected_pair().await;
    let sizes = [2048usize, 100 * 1024, 1024 * 1024, 48 * 1024 * 1024];
    let payloads: Vec<Vec<u8>> = sizes.iter().map(|size| payload(*size)).collect();
    let deadline = Duration::from_secs(60);

    let (r0, r1, r2, r3) = tokio::join!(
        f.send_bulk(0, &payloads[0], deadline),
        f.send_bulk(1, &payloads[1], deadline),
        f.send_bulk(2, &payloads[2], deadline),
        f.send_bulk(3, &payloads[3], deadline),
    );
    for (stream_id, (result, size)) in [r0, r1, r2, r3].into_iter().zip(sizes).enumerate() {
        let delivered = result.unwrap_or_else(|error| panic!("stream {stream_id}: {error}"));
        assert_eq!(delivered.bytes_transferred, size as u64, "stream {stream_id}");
    }

    transfers_completed(&f.router, sizes.len()).await;
    let mut completed: Vec<(u8, u64)> =
        f.router.bulk_completes.lock().iter().map(|complete| (complete.stream_id, complete.total_bytes)).collect();
    completed.sort_unstable();
    let expected: Vec<(u8, u64)> = (0u8..).zip(sizes.iter().map(|size| *size as u64)).collect();
    assert_eq!(completed, expected);
    assert!(!f.phase().is_terminal(), "the session outlives the saturated pool");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sequential_bulk_transfers_10x() {
    let f = connected_pair().await;

    for i in 0..10u8 {
        let payload = vec![i; 256 * 1024];
        f.send_bulk(i, &payload, Duration::from_secs(10)).await
            .unwrap_or_else(|e| panic!("transfer {i} failed: {e:?}"));
    }

    transfers_completed(&f.router, 10).await;
    let completes = f.router.bulk_completes.lock();
    assert_eq!(completes.len(), 10, "all 10 transfers must complete");
}
