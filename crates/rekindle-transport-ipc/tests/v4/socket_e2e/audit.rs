//! The audit chain under real traffic. Each end chains every packet it
//! sends and receives and checks the other's checkpoints; a divergence or
//! an unfillable gap ends the session. These carry traffic, then wait for
//! the chains to be compared past it in both directions
//! (`chains_compared`), and require the session to be alive after.

use std::time::Duration;

use super::harness::*;

/// The bound on a session that never gets to compare its chains: several
/// heartbeat intervals (1 s in tests) on a machine however loaded.
const COMPARED_WITHIN: Duration = Duration::from_secs(15);

#[tokio::test]
async fn a_session_survives_its_checkpoints_across_sustained_requests() {
    let f = connected_pair().await;
    for i in 0..50u16 {
        f.send_request(&i.to_le_bytes(), TEST_TIMEOUT).await.unwrap_or_else(|error| panic!("request {i}: {error}"));
    }
    chains_compared(&f, COMPARED_WITHIN).await;

    assert!(!f.phase().is_terminal(), "no chain divergence ended the session");
    f.send_request(b"after", TEST_TIMEOUT).await.expect("the session still carries requests");
    assert_eq!(f.router.requests.lock().len(), 51);
}

/// Both chains re-anchor at the first packet of the next key epoch, on both
/// ends alike: checkpoints taken after a rotation still agree.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_chains_agree_across_key_rotations() {
    let f = connected_pair().await;
    for round in 0..3u8 {
        for i in 0..50u8 {
            f.send_request(&[round, i], TEST_TIMEOUT).await.unwrap_or_else(|error| panic!("request {round}/{i}: {error}"));
        }
        f.rotate_keys().await.unwrap_or_else(|error| panic!("rotation {round}: {error}"));
    }
    for i in 0..50u8 {
        f.send_request(&[3, i], TEST_TIMEOUT).await.unwrap_or_else(|error| panic!("request 3/{i}: {error}"));
    }
    chains_compared(&f, COMPARED_WITHIN).await;

    assert!(!f.phase().is_terminal(), "no chain divergence ended the session");
    f.send_request(b"after", TEST_TIMEOUT).await.expect("the session still carries requests");
    assert_eq!(f.router.requests.lock().len(), 201);
}

#[tokio::test]
async fn unacknowledged_traffic_opens_no_gap() {
    let f = connected_pair().await;
    // Notifies are not awaited, so they are in flight together.
    for i in 0..499u16 {
        f.send_notify(&i.to_le_bytes()).await.unwrap_or_else(|error| panic!("notify {i}: {error}"));
    }
    f.send_request(&499u16.to_le_bytes(), TEST_TIMEOUT).await.expect("the request behind them is delivered");

    let notified: Vec<Vec<u8>> = f.router.notifications.lock().iter().map(|notify| notify.payload.to_vec()).collect();
    let expected: Vec<Vec<u8>> = (0..499u16).map(|i| i.to_le_bytes().to_vec()).collect();
    assert_eq!(notified, expected, "every notify, once, in order");
    assert!(!f.phase().is_terminal());
}

#[tokio::test]
async fn a_bulk_transfers_chunks_are_chained_and_the_session_survives() {
    let f = connected_pair().await;
    let data = payload(4 * 1024 * 1024);
    f.send_bulk(0, &data, Duration::from_secs(30)).await.expect("the transfer is acknowledged");
    chains_compared(&f, COMPARED_WITHIN).await;

    assert!(!f.phase().is_terminal(), "the chunks' links agree on both ends");
    f.send_request(b"after", TEST_TIMEOUT).await.expect("the session still carries requests");
}
