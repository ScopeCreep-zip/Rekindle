//! Peer publications outlive Veilid import eviction.

use std::sync::Arc;

use rekindle_records::port::{
    AppCallId, AppMessagePort, PeerTarget, PortError, PortSet, RecordPort, RecordStore,
};
use rekindle_types::config::{SafetyProfile, TransportConfig};

use super::{cache, cached, cached_route};
use crate::broadcast::node::TransportNode;
use crate::liveness::receipt_tests::OneRoute;

struct NoRecords;

impl RecordStore for NoRecords {
    fn start_session(&self) -> Result<Arc<dyn RecordPort>, PortError> {
        Err(PortError::Routing("no records here".into()))
    }
}

struct NoMessages;

#[async_trait::async_trait]
impl AppMessagePort for NoMessages {
    async fn send(
        &self,
        _target: &PeerTarget,
        _profile: &SafetyProfile,
        _message: Vec<u8>,
    ) -> Result<(), PortError> {
        Err(PortError::Routing("no messages here".into()))
    }

    async fn call(
        &self,
        _target: &PeerTarget,
        _profile: &SafetyProfile,
        _message: Vec<u8>,
    ) -> Result<Vec<u8>, PortError> {
        Err(PortError::Routing("no calls here".into()))
    }

    async fn reply(&self, _call_id: AppCallId, _message: Vec<u8>) -> Result<(), PortError> {
        Ok(())
    }
}

fn node() -> (Arc<OneRoute>, TransportNode) {
    let routes = OneRoute::new();
    let ports = PortSet {
        records: Arc::new(NoRecords),
        routes: routes.clone(),
        messages: Arc::new(NoMessages),
        lifecycle: None,
    };
    let session = Arc::new(parking_lot::RwLock::new(None));
    let node = TransportNode::adopt_outbound(TransportConfig::default(), ports, session);
    (routes, node)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_dead_report_retains_the_blob_for_the_very_next_send() {
    let (routes, node) = node();
    let now = tokio::time::Instant::now();
    cache(&node, "ola", b"old".to_vec());
    assert_eq!(cached_route(&node, "ola").unwrap().1.as_str(), "old");
    assert_eq!(node.on_dead_remote_routes(&["old".into()]), ["ola"]);
    assert_eq!(cached(&node, "ola").as_deref(), Some(b"old".as_slice()));
    assert_eq!(cached_route(&node, "ola").unwrap().1.as_str(), "old");
    assert_eq!(routes.imports(), 2);
    assert_eq!(now.elapsed(), std::time::Duration::ZERO);

    cache(&node, "ola", b"new".to_vec());
    assert_eq!(cached_route(&node, "ola").unwrap().1.as_str(), "new");

    cache(&node, "ola", vec![0xff]);
    assert!(cached_route(&node, "ola").is_none());
    assert_eq!(routes.imports(), 4);
    assert_eq!(cached(&node, "ola"), None, "an invalid blob is forgotten");
}
