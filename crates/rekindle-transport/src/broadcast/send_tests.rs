use super::*;
use crate::liveness::receipt_tests::OneRoute;
use rekindle_records::port::AppCallId;
use rekindle_types::config::SafetyProfile;

struct TimeoutPort;

#[async_trait::async_trait]
impl AppMessagePort for TimeoutPort {
    async fn send(
        &self,
        _: &PeerTarget,
        _: &SafetyProfile,
        _: Vec<u8>,
    ) -> std::result::Result<(), PortError> {
        unreachable!("call test")
    }

    async fn call(
        &self,
        _: &PeerTarget,
        _: &SafetyProfile,
        _: Vec<u8>,
    ) -> std::result::Result<Vec<u8>, PortError> {
        Err(PortError::Timeout("private-upstream-route".into()))
    }

    async fn reply(&self, _: AppCallId, _: Vec<u8>) -> std::result::Result<(), PortError> {
        unreachable!("call test")
    }
}

#[tokio::test]
async fn outbound_timeout_can_be_displayed_without_exposing_route_ids() {
    let caller = AppCaller::new(
        Arc::new(TimeoutPort),
        OneRoute::new(),
        Arc::new(TransportConfig::default()),
    );
    let target = PeerTarget::new("private-target-route".into());
    let error = caller.call_direct(&target, vec![42]).await.unwrap_err();
    assert!(error.retryable_dispatch());
    let message = error.to_string();
    assert!(message.contains("timed out"));
    assert!(!message.contains("private-target-route"));
    assert!(!message.contains("private-upstream-route"));
}
