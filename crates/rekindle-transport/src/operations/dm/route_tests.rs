//! A peer's route outlives Veilid's eviction of our import of it
//! (`RouteChange.dead_remote_routes` after one failed remote route test,
//! 0.5.8 `ping_validator.rs:706-752`): the blob stays cached and the very
//! next 1:1 send imports it again, since Veilid's import is idempotent and
//! rebuilds an absent entry (`route_remote.rs:21-28`). A blob that does not
//! import is forgotten.

use std::sync::Arc;

use rekindle_records::port::{
    AppCallId, AppMessagePort, PeerTarget, PortError, PortSet, RecordPort, RecordStore,
};
use rekindle_types::config::{SafetyProfile, TransportConfig};

use super::{cache, cache_unless_replaced, cached, cached_route};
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
async fn an_evicted_import_keeps_the_blob_and_the_next_send_imports_it_again() {
    let (routes, node) = node();
    let now = tokio::time::Instant::now();
    cache(&node, "ola", b"old".to_vec());
    assert_eq!(cached_route(&node, "ola").unwrap().1.as_str(), "old");
    assert_eq!(
        node.on_dead_remote_routes(&["old".into()]),
        ["ola"],
        "the peer holding the evicted blob is reported"
    );
    assert_eq!(
        cached(&node, "ola").as_deref(),
        Some(b"old".as_slice()),
        "the blob stays cached"
    );
    assert_eq!(
        cached_route(&node, "ola").unwrap().1.as_str(),
        "old",
        "the next send imports the same blob"
    );
    assert_eq!(routes.imports(), 2);
    assert_eq!(now.elapsed(), std::time::Duration::ZERO, "with no wait");

    cache(&node, "ola", vec![0xff]);
    assert!(cached_route(&node, "ola").is_none());
    assert_eq!(
        cached(&node, "ola"),
        None,
        "a blob that does not import is forgotten"
    );
}

/// Review finding 3: a suspect probe of route A that answers after the
/// peer's newer route B was cached leaves B; with A still cached, or none,
/// the answer caches A.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_late_probe_answer_never_puts_back_a_replaced_route() {
    let (_, node) = node();
    cache(&node, "peer", b"route-b".to_vec());
    cache_unless_replaced(&node, "peer", b"route-a".to_vec());
    assert_eq!(cached(&node, "peer").as_deref(), Some(&b"route-b"[..]));

    cache(&node, "peer", b"route-a".to_vec());
    cache_unless_replaced(&node, "peer", b"route-a".to_vec());
    assert_eq!(cached(&node, "peer").as_deref(), Some(&b"route-a"[..]));

    cache_unless_replaced(&node, "other", b"route-c".to_vec());
    assert_eq!(cached(&node, "other").as_deref(), Some(&b"route-c"[..]));
}
