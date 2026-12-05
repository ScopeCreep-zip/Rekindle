use rekindle_db::lock::NodeLockError;

use super::claim_runtime;

#[test]
fn only_one_host_can_claim_a_new_bus_endpoint() {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("runtime");
    let first = claim_runtime(&shared).unwrap();
    let second = claim_runtime(&shared).unwrap_err();
    assert!(matches!(
        second.downcast_ref::<NodeLockError>(),
        Some(NodeLockError::Held { .. })
    ));
    drop(first);
    assert!(claim_runtime(&shared).is_ok());
}
