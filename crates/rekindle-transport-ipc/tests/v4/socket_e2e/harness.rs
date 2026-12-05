//! Socket E2E test harness over the fixture module.

use std::path::Path;

#[allow(unused_imports)]
pub use rekindle_transport_ipc::fixture::{
    IpcFixture, IpcFixtureConfig, BoundServer, MockRouter, ReplyRouter,
    payload, get_rss_bytes, handshake_config, init_tracing, observed,
    TEST_TIMEOUT,
};
use rekindle_transport_ipc::v4::client::{ClientError, IpcClient};
use rekindle_transport_ipc::v4::router::ConnectionPhase;
use rekindle_transport_ipc::v4::session::admission::{AdmissionAudit, AdmissionEvent};

/// Connect a server+client pair with default test config.
pub async fn connected_pair() -> IpcFixture {
    init_tracing();
    IpcFixture::connect(IpcFixtureConfig::for_test()).await
}

/// Connect a server+client pair with custom config.
#[allow(dead_code)]
pub async fn connected_pair_with_config(config: IpcFixtureConfig) -> IpcFixture {
    init_tracing();
    IpcFixture::connect(config).await
}

/// Dial the server at `path` holding `server`'s key as `client`, with the
/// test session and handshake configs, within [`TEST_TIMEOUT`].
///
/// # Panics
///
/// When the dial does not end within the deadline.
#[allow(dead_code)]
pub async fn connect(path: &Path, server: &[u8; 32], client: &snow::Keypair) -> Result<IpcClient, ClientError> {
    tokio::time::timeout(
        TEST_TIMEOUT,
        IpcClient::connect(path, server, client, IpcFixtureConfig::for_test().to_session_config(), handshake_config()),
    )
    .await
    .expect("the dial ends within the deadline")
}

/// Wait until `holds` does, at most `within`; whether it came to. For what
/// a session does after the call that caused it has returned. `holds`
/// looks at what the fixture records (a router's deliveries and phases, a
/// server's admission decisions), and is looked at again each time
/// anything is recorded (`fixture::observed`): the test waits for the
/// effect, and `within` only bounds a session that never produces it.
#[allow(dead_code)]
pub async fn settles_within(within: std::time::Duration, holds: impl FnMut() -> bool) -> bool {
    observed().until(within, holds).await
}

/// Wait until `holds` of the server's counters, looked at again at every
/// heartbeat and audit event it counts; at most `within`.
///
/// # Panics
///
/// Naming `what`, when it does not come to hold.
#[allow(dead_code)]
pub async fn counted(
    counters: &rekindle_transport_ipc::v4::bulk::counters::BulkCounters,
    what: &str,
    within: std::time::Duration,
    holds: impl Fn(&rekindle_transport_ipc::v4::bulk::counters::CounterSnapshot) -> bool,
) {
    let reached = tokio::time::timeout(within, counters.until(holds)).await;
    assert!(reached.is_ok(), "{what} within {within:?}: {:?}", counters.snapshot());
}

/// Wait until both ends' audit chains have been compared past everything
/// sent before this call: a heartbeat is answered (traffic of the
/// session's own, after the test's), and then a checkpoint covering it is
/// verified. A divergence anywhere before ends the session instead.
///
/// # Panics
///
/// When neither comes within `within`.
#[allow(dead_code)]
pub async fn chains_compared(f: &IpcFixture, within: std::time::Duration) {
    let before = f.counters.snapshot();
    counted(&f.counters, "a heartbeat answered", within, |now| {
        now.heartbeat_pongs_accepted > before.heartbeat_pongs_accepted
    })
    .await;
    let answered = f.counters.snapshot();
    counted(&f.counters, "a checkpoint verified after the heartbeat", within, |now| {
        now.audit_checkpoints_verified > answered.audit_checkpoints_verified
    })
    .await;
}

/// [`settles_within`] the [`TEST_TIMEOUT`].
#[allow(dead_code)]
pub async fn settles(holds: impl FnMut() -> bool) -> bool {
    settles_within(TEST_TIMEOUT, holds).await
}

/// Wait until `holds` does, within [`TEST_TIMEOUT`].
///
/// # Panics
///
/// Naming `what`, when it does not.
#[allow(dead_code)]
pub async fn eventually(what: &str, holds: impl FnMut() -> bool) {
    assert!(settles(holds).await, "{what} within the deadline");
}

/// Wait until the server's application has been told that `count` inbound
/// transfers completed (`on_bulk_complete`). It is told after it has been
/// given every chunk of each, which is some time after the sender's
/// acknowledgement: the acknowledgement says the transport holds the
/// transfer verified, not that the application has taken it.
///
/// # Panics
///
/// When it is not told of that many within [`TEST_TIMEOUT`].
#[allow(dead_code)]
pub async fn transfers_completed(router: &MockRouter, count: usize) {
    eventually("the application is told its transfers completed", || router.bulk_completes.lock().len() >= count).await;
}

/// Wait until the server's router has been told of a change to `phase`,
/// within [`TEST_TIMEOUT`]; whether it was.
#[allow(dead_code)]
pub async fn reached(router: &MockRouter, phase: ConnectionPhase) -> bool {
    settles(|| router.state_changes.lock().iter().any(|change| change.new_phase == phase)).await
}

/// Whether `client`'s delivery ends within [`TEST_TIMEOUT`]: what the
/// session delivered before it ended is taken first, then the end.
#[allow(dead_code)]
pub async fn delivery_ends(client: &IpcClient) -> bool {
    tokio::time::timeout(TEST_TIMEOUT, async { while client.recv().await.is_some() {} }).await.is_ok()
}

/// The arena writes `f`'s client receives until `count` have arrived or
/// `within` has passed, each one's bytes.
#[cfg(target_os = "linux")]
#[allow(dead_code)]
pub async fn arena_writes(f: &IpcFixture, count: usize, within: std::time::Duration) -> Vec<Vec<u8>> {
    use rekindle_transport_ipc::v4::client::Inbound;
    let mut writes = Vec::new();
    let deadline = tokio::time::Instant::now() + within;
    while writes.len() < count {
        match tokio::time::timeout_at(deadline, f.recv()).await {
            Ok(Some(Inbound::ArenaWrite { data, .. })) => writes.push(data),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
    writes
}

/// The phases the server's router was told of, in order.
#[allow(dead_code)]
pub fn phases(router: &MockRouter) -> Vec<ConnectionPhase> {
    router.state_changes.lock().iter().map(|change| change.new_phase).collect()
}

/// Every admission event a server recorded, in order.
#[derive(Default)]
#[allow(dead_code)]
pub struct Recorded(pub parking_lot::Mutex<Vec<AdmissionEvent>>);

impl AdmissionAudit for Recorded {
    fn record(&self, event: &AdmissionEvent) {
        self.0.lock().push(event.clone());
        observed().happened();
    }
}
