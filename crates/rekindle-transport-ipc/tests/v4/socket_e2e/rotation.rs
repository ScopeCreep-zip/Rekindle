//! Key rotation tests — proves post-rotation frames decrypt correctly
//! through the full io_uring read/write pipeline with epoch-tagged AEAD.

use std::time::Duration;

use super::harness::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rotation_preserves_bidirectional_communication() {
    init_tracing();
    let f = connected_pair().await;

    f.send_request(b"pre-rotation", TEST_TIMEOUT).await
        .expect("pre-rotation request must succeed");

    f.rotate_keys().await
        .expect("rotation must complete");

    f.send_request(b"post-rotation", TEST_TIMEOUT).await
        .expect("post-rotation request must succeed — new keys must match");

    let bulk_data = vec![0xCC; 64 * 1024];
    f.send_bulk(0, &bulk_data, Duration::from_secs(10)).await
        .expect("post-rotation bulk transfer must succeed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rotation_on_idle_session() {
    init_tracing();
    let f = connected_pair().await;

    f.rotate_keys().await
        .expect("rotation on idle session must succeed");

    f.send_request(b"alive-after-rotation", TEST_TIMEOUT).await
        .expect("session must be functional after rotation");
}

/// A second rotation releases the first epoch's keys: an end holds two
/// epochs' keys, and the next takes the place of the one before the
/// last (`FrameDecoder::install_epoch_keys`). Nothing still in flight
/// needs them, and the session carries requests and a transfer after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_carries_traffic_after_the_first_epochs_keys_are_released() {
    init_tracing();
    let f = connected_pair().await;

    f.rotate_keys().await.expect("first rotation");
    f.send_request(b"after-r1", TEST_TIMEOUT).await.expect("after first");

    f.rotate_keys().await.expect("second rotation");
    f.send_request(b"after-r2", TEST_TIMEOUT).await.expect("after second");

    let bulk = payload(64 * 1024);
    let delivered = f.send_bulk(0, &bulk, Duration::from_secs(10)).await.expect("a transfer under the third epoch's keys");
    assert_eq!(delivered.bytes_transferred, bulk.len() as u64);
}

/// The listener rotates the session's keys as the dialler does, and the
/// session carries requests each way under the next epoch's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_listener_rotates_the_keys_and_the_session_goes_on() {
    init_tracing();
    let f = connected_pair().await;
    let listener = f.listener();

    listener.rotate_keys().await.expect("a rotation the listener begins completes");
    // Both ends put the next epoch's keys in force.
    counted(&f.counters, "both ends rotate", TEST_TIMEOUT, |now| now.key_rotations == 2).await;
    let answer = f.request_reply(b"after", TEST_TIMEOUT).await.expect("the dialler's request is answered under the new keys");
    assert_eq!(&answer.payload[..], b"after");
    f.send_bulk(0, &payload(64 * 1024), Duration::from_secs(10)).await.expect("a transfer under the new keys");
}

/// Both ends begin a rotation together: both callers are told theirs
/// completed, and every rotation there was is installed by both ends.
/// Begun close enough to cross on the wire they are one rotation, the
/// dialler's (`handlers::channel::rotate`, whose own tests hold that case
/// by construction); begun one after the other they are two. A socket
/// does not let a test choose which.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rotations_both_ends_begin_together_complete_for_both_callers_and_both_ends() {
    init_tracing();
    let f = connected_pair().await;
    let listener = f.listener();

    let (diallers, listeners) = tokio::join!(f.rotate_keys(), listener.rotate_keys());
    diallers.expect("the dialler's rotation completes");
    listeners.expect("the listener's caller is told the rotation completed");
    // A request and its answer cross after both: each end has handled
    // every rotation frame its peer sent before them, so what is counted
    // is final.
    f.request_reply(b"after", TEST_TIMEOUT).await.expect("the session carries requests after it");
    let installed = f.counters.snapshot().key_rotations;
    assert!(installed == 2 || installed == 4, "one rotation or two, each installed by both ends: {installed}");
}

/// A rotation asked of a session that has ended is told how it ended, as
/// every other call made after the end is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_asked_of_a_session_that_ended_is_told_how_it_ended() {
    use rekindle_transport_ipc::v4::client::RotateError;

    init_tracing();
    let f = connected_pair().await;
    f.cancel.cancel();
    tokio::time::timeout(TEST_TIMEOUT, f.closed()).await.expect("the dialler's session ends with its listener");

    let asked = f.rotate_keys().await;
    assert!(matches!(asked, Err(RotateError::SessionEnded(Some(_)))), "{asked:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rotation_20_cycles() {
    init_tracing();
    let f = connected_pair().await;

    for i in 0..20 {
        f.rotate_keys().await
            .unwrap_or_else(|e| panic!("rotation {i} failed: {e:?}"));
        f.send_request(
            format!("alive-{i}").as_bytes(),
            TEST_TIMEOUT,
        ).await
            .unwrap_or_else(|e| panic!("request after rotation {i} failed: {e:?}"));
    }

    let bulk = vec![0xFF; 64 * 1024];
    f.send_bulk(0, &bulk, Duration::from_secs(10)).await
        .expect("bulk after 20 rotations must succeed");
}
