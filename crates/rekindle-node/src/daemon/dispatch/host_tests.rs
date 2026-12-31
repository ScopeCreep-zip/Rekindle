use super::*;
use crate::host::test_fixtures::{ask, create_ann, offline_host};

/// With no node the Host says it is detached: a window draws that, where a
/// refusal would leave it with an error and no state. The keys are the ones
/// the windows read (`src/ipc/commands/types.ts`, `NetworkStatus`).
#[tokio::test]
async fn without_a_node_the_network_status_is_detached() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let state = serde_json::to_value(ask(&host, NetworkStatus).await).unwrap();
    assert_eq!(state["attachmentState"], "detached");
    assert_eq!(state["isAttached"], false);
    assert_eq!(state["publicInternetReady"], false);
    assert_eq!(state["generalRoute"], "idle");
    assert_eq!(state["mediaRoute"], "idle");
    assert_eq!(state["bars"], 0);
    assert!(state["canWrite"].is_boolean(), "{state}");
    assert!(state["ownRecords"].is_string(), "{state}");
    assert!(state["ownRecordsError"].is_null(), "{state}");
    assert!(state["routePaused"].is_null(), "{state}");
    for class in ["general", "media"] {
        let down = &state["ownRouteDown"];
        assert!(
            down.get(class).is_some_and(serde_json::Value::is_null),
            "{state}"
        );
    }
}
