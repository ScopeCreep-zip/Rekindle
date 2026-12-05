//! Resident memory of a session under sustained transfers.
//!
//! Resident memory is the process's, so this is the only test of its
//! binary: nothing else allocates while it measures.

use std::time::{Duration, Instant};

use rekindle_transport_ipc::fixture::{get_rss_bytes, init_tracing, payload, IpcFixture, IpcFixtureConfig};
use rekindle_transport_ipc::v4::bulk::{BulkConfig, BulkResources};

/// Many transfers on one session hold no more memory than a fixed margin
/// over the retention bound: nothing accumulates per transfer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sustained_transfers_do_not_accumulate_memory() {
    /// Room for the runtime and allocator slack.
    const MARGIN: usize = 80 * 1024 * 1024;
    init_tracing();
    // Every bulk buffer is made, and resident, before anything is
    // measured: a buffer first needed halfway is 16 MiB that no transfer
    // accumulated.
    let bulk_config = BulkConfig::default();
    let bulk = BulkResources::new(&BulkConfig {
        resident_at_start: bulk_config.send_buffers.max(bulk_config.recv_buffers),
        ..bulk_config
    })
    .expect("the default policies divide the default resources");
    let config = IpcFixtureConfig {
        retention_max_bytes: Some(4 * 1024 * 1024),
        retention_max_frames: Some(64),
        bulk: Some(std::sync::Arc::clone(&bulk)),
        ..IpcFixtureConfig::for_test()
    };
    let f = IpcFixture::connect(config).await;
    let data = payload(1024 * 1024);
    // The recording router keeps a copy of every chunk it is delivered;
    // that is the test's own memory, not the transport's, so it is let go
    // after each transfer.
    let forget_recorded = || f.router.bulk_chunks.lock().clear();

    for _ in 0..5 {
        f.send_bulk(0, &data, Duration::from_secs(30)).await.expect("warm-up transfer");
        forget_recorded();
    }
    let before = get_rss_bytes();
    let pools_before = bulk.stats();
    let started = Instant::now();
    for i in 0..200 {
        f.send_bulk(0, &data, Duration::from_secs(30)).await.unwrap_or_else(|error| panic!("transfer {i}: {error}"));
        forget_recorded();
    }
    let growth = get_rss_bytes().saturating_sub(before);
    let pools = bulk.stats();

    assert_eq!(
        (pools.send.made, pools.recv.made),
        (pools_before.send.made, pools_before.recv.made),
        "no bulk buffer is made once all are",
    );
    assert!(
        growth < MARGIN,
        "resident memory grew {} MiB over 200 one-MiB transfers; pools {pools:?}",
        growth / (1024 * 1024),
    );
    assert!(started.elapsed() < Duration::from_secs(120), "200 transfers took {:?}", started.elapsed());
}
