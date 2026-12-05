use super::*;
#[test]
fn the_deadline_bounds_veilids_four_hop_wait_and_dispatch() {
    use rekindle_types::config::SAFETY_ROUTE_HOP_COUNT;

    assert_eq!(CALL_TIMEOUT_MS, 5_000, "Veilid's rpc.timeout_ms");
    let extra_hops = (2 * u64::from(SAFETY_ROUTE_HOP_COUNT)).saturating_sub(4);
    let routed_timeout = CALL_TIMEOUT_MS + CALL_TIMEOUT_MS * 10 / 100 * extra_hops;
    assert_eq!(answer_wait(), Duration::from_millis(routed_timeout));
    assert_eq!(answer_wait(), Duration::from_secs(7));
    assert!(app_call_deadline() > answer_wait());
    assert_eq!(app_call_deadline(), Duration::from_secs(12));
}

/// A port whose calls and sends never resolve.
struct Hung;

#[async_trait::async_trait]
impl AppMessagePort for Hung {
    async fn send(&self, _: &PeerTarget, _: &SafetyProfile, _: Vec<u8>) -> Result<(), PortError> {
        std::future::pending().await
    }
    async fn call(
        &self,
        _: &PeerTarget,
        _: &SafetyProfile,
        _: Vec<u8>,
    ) -> Result<Vec<u8>, PortError> {
        std::future::pending().await
    }
    async fn reply(&self, _: AppCallId, _: Vec<u8>) -> Result<(), PortError> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_that_never_resolves_times_out_at_the_deadline() {
    let port = Bounded::wrap(Arc::new(Hung));
    let target = PeerTarget::new("route".into());
    let profile = SafetyProfile::default_text();
    let started = tokio::time::Instant::now();
    let called = port.call(&target, &profile, vec![1]).await;
    assert!(matches!(called, Err(PortError::Timeout(ref m)) if m.contains("unresolved")));
    assert_eq!(started.elapsed(), app_call_deadline());
}

#[tokio::test(start_paused = true)]
async fn a_send_that_never_dispatches_fails_at_its_deadline() {
    let port = Bounded::wrap(Arc::new(Hung));
    let target = PeerTarget::new("route".into());
    let profile = SafetyProfile::default_text();
    let started = tokio::time::Instant::now();
    let sent = port.send(&target, &profile, vec![1]).await;
    assert!(matches!(sent, Err(PortError::Send(ref m)) if m.contains("not dispatched")));
    assert_eq!(started.elapsed(), app_message_deadline());
}

#[tokio::test]
async fn local_route_retry_replays_the_bytes_once_and_converts_second_failure() {
    use std::cell::Cell;

    let attempts = Cell::new(0);
    let result = retry_local_route(vec![1, 2], |bytes| {
        assert_eq!(bytes, [1, 2]);
        attempts.set(attempts.get() + 1);
        std::future::ready(Err::<(), _>(PortError::LocalRouteLost("released".into())))
    })
    .await;
    assert_eq!(attempts.get(), 2);
    assert_eq!(result, Err(PortError::Send("released".into())));
}
