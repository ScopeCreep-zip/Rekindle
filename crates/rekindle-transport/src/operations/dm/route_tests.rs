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

use super::{
    cache, cache_if_unchanged, cached, cached_at, cached_route, invalidate, invalidate_blob,
};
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

/// Veilid's eviction of an import keeps the blob held, but no send imports
/// it from memory (defect 154: a superseded blob was imported and sent into
/// round after round). A read naming it again does not re-admit it either
/// (defect 171, #134 pair run 3b: frames sent on it were lost); an answer
/// over it does, and the next send imports it at once, with no wait.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_evicted_import_keeps_the_blob_and_imports_it_again_once_a_read_names_it() {
    let (routes, node) = node();
    let now = tokio::time::Instant::now();
    cache(&node, "ola", b"old".to_vec());
    assert_eq!(cached_route(&node, "ola").unwrap().1.as_str(), "old");
    assert_eq!(
        node.on_dead_remote_routes(&["old".into()]),
        ["ola"],
        "the peer holding the evicted blob is reported"
    );
    assert_eq!(cached(&node, "ola"), None, "no cache hit before a read");
    assert!(cached_route(&node, "ola").is_none(), "nor an import");
    assert_eq!(
        cached_at(&node, "ola").0.as_deref(),
        Some(b"old".as_slice()),
        "the blob stays held"
    );
    cache(&node, "ola", b"old".to_vec());
    assert!(
        cached_route(&node, "ola").is_none(),
        "the read named the same blob: still suspect, not imported"
    );
    let generation = cached_at(&node, "ola").1;
    assert!(super::readmit_if_unchanged(
        &node,
        "ola",
        b"old".to_vec(),
        generation
    ));
    assert_eq!(
        cached_route(&node, "ola").unwrap().1.as_str(),
        "old",
        "an answer over it re-admitted it: the next send imports it"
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

/// Review of cut 1, finding 4: a probe of route A answers late. Any
/// change of the cached route since the probe began (a newer B, B
/// withdrawn, B invalidated by a failed send) leaves the change in place;
/// with nothing changed, or only A cached again, the answer caches A.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_late_probe_answer_never_undoes_a_route_change() {
    let (_, node) = node();
    let a = b"route-a".to_vec();
    cache(&node, "peer", a.clone());

    let (_, began) = cached_at(&node, "peer");
    cache(&node, "peer", b"route-b".to_vec());
    assert!(!cache_if_unchanged(&node, "peer", a.clone(), began));
    assert_eq!(
        cached(&node, "peer").as_deref(),
        Some(&b"route-b"[..]),
        "a newer B stays"
    );

    let (_, began) = cached_at(&node, "peer");
    invalidate(&node, "peer");
    assert!(!cache_if_unchanged(&node, "peer", a.clone(), began));
    assert_eq!(cached(&node, "peer"), None, "a withdrawal stays");

    cache(&node, "peer", b"route-b".to_vec());
    let (_, began) = cached_at(&node, "peer");
    invalidate_blob(&node, "peer", b"route-b");
    assert!(!cache_if_unchanged(&node, "peer", a.clone(), began));
    assert_eq!(cached(&node, "peer"), None, "an invalidation stays");

    let (_, began) = cached_at(&node, "peer");
    assert!(cache_if_unchanged(&node, "peer", a.clone(), began));
    assert_eq!(
        cached(&node, "peer"),
        Some(a.clone()),
        "nothing changed: A is cached"
    );

    let (_, began) = cached_at(&node, "peer");
    cache(&node, "peer", a.clone());
    assert!(
        cache_if_unchanged(&node, "peer", a, began),
        "the same blob cached again is no change"
    );
}

/// Review of cut 1 (third review, 1): the suspect round reads the held
/// route and its generation together, before the profile read awaits. A
/// route installed between that capture and the probe's answer (the watch
/// installing B while a lagging replica returned A) wins: the answer of A
/// neither caches A nor clears the peer's failure state.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_probe_answer_after_a_route_change_since_its_capture_changes_nothing() {
    use super::super::route_health::settle_answer;
    let (_, node) = node();
    let a = b"route-a".to_vec();
    cache(&node, "peer", a.clone());
    let live = node.liveness();
    let (held, began) = cached_at(&node, "peer");
    assert_eq!(held.as_deref(), Some(&a[..]));
    live.begin_round("peer", held);
    assert!(live.failure_cached("peer", &a), "A is under suspicion");

    cache(&node, "peer", b"route-b".to_vec());
    assert_eq!(settle_answer(&node, "peer", a.clone(), began), None);
    assert_eq!(
        cached(&node, "peer").as_deref(),
        Some(&b"route-b"[..]),
        "B stays"
    );
    assert!(
        live.failure_cached("peer", &a),
        "the failure state is not cleared"
    );

    let (_, began) = cached_at(&node, "peer");
    assert!(settle_answer(&node, "peer", a.clone(), began).is_some());
    assert_eq!(
        cached(&node, "peer"),
        Some(a.clone()),
        "nothing moved: A is cached"
    );
    assert!(
        !live.failure_cached("peer", &a),
        "and its failure state cleared"
    );
}
