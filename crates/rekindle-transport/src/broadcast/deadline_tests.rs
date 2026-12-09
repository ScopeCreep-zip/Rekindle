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
    let port = Bounded::wrap(
        Arc::new(Hung),
        crate::liveness::receipt_tests::OneRoute::new(),
    );
    let target = PeerTarget::new("route".into());
    let profile = SafetyProfile::default_text();
    let started = tokio::time::Instant::now();
    let called = port.call(&target, &profile, vec![1]).await;
    assert!(matches!(called, Err(PortError::Timeout(ref m)) if m.contains("unresolved")));
    assert_eq!(started.elapsed(), app_call_deadline());
}

#[tokio::test(start_paused = true)]
async fn local_route_send_deadline_reports_unconfirmed() {
    let port = Bounded::wrap(
        Arc::new(Hung),
        crate::liveness::receipt_tests::OneRoute::new(),
    );
    let target = PeerTarget::new("route".into());
    let profile = SafetyProfile::default_text();
    let started = tokio::time::Instant::now();
    let sent = port.send(&target, &profile, vec![1]).await;
    assert!(matches!(sent, Err(PortError::Timeout(ref m)) if m.contains("unconfirmed")));
    assert_eq!(started.elapsed(), app_message_deadline());
}

struct Scripted {
    results: parking_lot::Mutex<std::collections::VecDeque<Result<(), PortError>>>,
}

impl Scripted {
    fn attempt(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        payload: &[u8],
    ) -> Result<(), PortError> {
        assert_eq!(target.as_str(), "peer-import");
        assert_eq!(profile.stability, SafetyProfile::default_text().stability);
        assert_eq!(profile.sequencing, SafetyProfile::default_text().sequencing);
        assert_eq!(payload, [1, 2]);
        self.results.lock().pop_front().expect("unexpected attempt")
    }
}

#[async_trait::async_trait]
impl AppMessagePort for Scripted {
    async fn send(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        message: Vec<u8>,
    ) -> Result<(), PortError> {
        self.attempt(target, profile, &message)
    }

    async fn call(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        message: Vec<u8>,
    ) -> Result<Vec<u8>, PortError> {
        self.attempt(target, profile, &message)?;
        Ok(message)
    }

    async fn reply(&self, _: AppCallId, _: Vec<u8>) -> Result<(), PortError> {
        Ok(())
    }
}

#[tokio::test]
async fn only_no_connection_reimports_once_at_send_and_call_entry_points() {
    let lost = PortError::RouteUnusable("no connection".into());
    let ambiguous = PortError::Routing("ambiguous internal error".into());
    let temporary = PortError::Unreachable("try again".into());
    let timeout = PortError::Timeout("reply not received".into());
    for (results, expected) in [
        (vec![Err(lost.clone()), Ok(())], Ok(())),
        (
            vec![Err(lost.clone()), Err(lost.clone())],
            Err(lost.clone()),
        ),
        (vec![Err(timeout.clone())], Err(timeout)),
        (vec![Err(temporary.clone())], Err(temporary)),
        (vec![Err(ambiguous.clone())], Err(ambiguous)),
        (
            vec![Err(PortError::Send("invalid argument".into()))],
            Err(PortError::Send("invalid argument".into())),
        ),
    ] {
        let inner = Arc::new(Scripted {
            results: parking_lot::Mutex::new(results.clone().into()),
        });
        let routes = crate::liveness::receipt_tests::OneRoute::new();
        let port = Bounded::wrap(inner.clone(), routes.clone());
        let target = PeerTarget::imported("peer-import".into(), b"peer-import");
        let expected_imports = u32::from(results.len() == 2);
        let invalidates = |outcome: &Result<(), PortError>| {
            matches!(
                outcome,
                Err(PortError::RouteUnusable(_) | PortError::Routing(_))
            )
        };
        let expected_invalidations =
            u32::try_from(results.iter().filter(|result| invalidates(result)).count()).unwrap();
        let profile = SafetyProfile::default_text();
        assert_eq!(port.send(&target, &profile, vec![1, 2]).await, expected);
        assert!(inner.results.lock().is_empty());
        assert_eq!(routes.imports(), expected_imports);
        assert_eq!(routes.invalidations(), expected_invalidations);
        *inner.results.lock() = results.into();
        assert_eq!(
            port.call(&target, &profile, vec![1, 2]).await,
            expected.map(|()| vec![1, 2])
        );
        assert!(inner.results.lock().is_empty());
        assert_eq!(routes.imports(), 2 * expected_imports);
        assert_eq!(routes.invalidations(), 2 * expected_invalidations);
    }
}
