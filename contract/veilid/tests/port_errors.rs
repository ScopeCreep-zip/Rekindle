//! The `VeilidAPIError` -> port error mapping (`dht/backend.rs` `dht_error`,
//! the pool's `to_port`/`set_failed`, `ports.rs` `send_error` and
//! `detach_result`) on the errors veilid-core's mock API actually returns.

use std::sync::Arc;

use rekindle_protocol::dht::backend::VeilidDht;
use rekindle_protocol::dht::pool::{set_failed, to_port};
use rekindle_protocol::error::ProtocolError;
use rekindle_protocol::own_routes::private_route_spec;
use rekindle_protocol::ports::{peer_route_unusable, VeilidPorts};
use rekindle_protocol::RekindleNode;
use rekindle_records::port::{
    DhtBackend, DhtErrorKind, OpenIntent, PeerTarget, PortError, RecordSchema, RouteClass,
    SetOutcome,
};
use rekindle_route::ordered_watch::Follow;
use rekindle_veilid_contract::{attach_mock, node_config, profile, start_node, MockNode};
use tokio::sync::watch;
use veilid_core::VeilidAPIError;

/// A well-formed record key no node created (bytes 1..=32).
const UNKNOWN_KEY: &str = "VLD0:AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA";

/// A well-formed route id no node allocated (bytes 1..=32).
const UNKNOWN_ROUTE: &str = "VLD0:AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA";

fn backend(node: &MockNode) -> VeilidDht {
    VeilidDht::new(&node.api, &profile()).expect("backend")
}

/// Each mock refusal reaches the pool as the kind Veilid named, with
/// Veilid's text, and classifies as the pool reads that kind.
#[tokio::test]
async fn dht_refusals_keep_their_kind_and_classify() {
    let a = start_node("errors-dht-a").await;
    let b = start_node("errors-dht-b").await;
    let dht_a = backend(&a);
    let dht_b = backend(&b);
    let created = dht_a
        .create(&RecordSchema::Dflt { owner_subkeys: 1 }, None)
        .await
        .expect("create");

    // No node holds it: `KeyNotFound` (`mock/records.rs:236-241`),
    // unreachable to the pool.
    let missing = dht_b
        .open(UNKNOWN_KEY, None, OpenIntent::Check)
        .await
        .expect_err("unknown");
    assert_eq!(missing.kind, DhtErrorKind::KeyNotFound, "{missing}");
    assert!(matches!(to_port(&missing), PortError::Unreachable(_)));

    // Not open on b: `InvalidArgument` "record not open"
    // (`mock/records.rs:115-124`), a DHT error.
    let not_open = dht_b
        .set(&created.key, 0, b"x".to_vec(), created.owner.as_ref())
        .await
        .expect_err("not open on b");
    assert_eq!(not_open.kind, DhtErrorKind::InvalidArgument, "{not_open}");
    assert!(not_open.message.contains("record not open"), "{not_open}");
    assert!(matches!(set_failed(&not_open), Err(PortError::Dht(_))));

    // Open with no writer: `Generic` "value is not writable"
    // (`mock/records.rs:560-562`).
    dht_b
        .open(&created.key, None, OpenIntent::Check)
        .await
        .expect("open");
    let read_only = dht_b
        .set(&created.key, 0, b"x".to_vec(), None)
        .await
        .expect_err("no writer");
    assert_eq!(read_only.kind, DhtErrorKind::Generic, "{read_only}");
    assert!(matches!(to_port(&read_only), PortError::Dht(_)));

    // Detached: a write `TryAgain`s (`mock/records.rs:611-615`), which
    // the pool reads as `Offline`; an open that must reach the network
    // does too (:229-233), unreachable to the pool.
    b.api.detach().await.expect("detach");
    let offline = dht_b
        .set(&created.key, 0, b"x".to_vec(), created.owner.as_ref())
        .await
        .expect_err("offline");
    assert_eq!(offline.kind, DhtErrorKind::TryAgain, "{offline}");
    assert_eq!(set_failed(&offline), Ok(SetOutcome::Offline));
    let unheld = dht_b
        .open(UNKNOWN_KEY, None, OpenIntent::Check)
        .await
        .expect_err("offline open");
    assert_eq!(unheld.kind, DhtErrorKind::TryAgain, "{unheld}");
    assert!(matches!(to_port(&unheld), PortError::Unreachable(_)));

    // Shut down: `NotInitialized`, with Veilid's text.
    b.api.clone().shutdown().await;
    let gone = dht_b
        .open(&created.key, None, OpenIntent::Check)
        .await
        .expect_err("shut down");
    assert_eq!(gone.kind, DhtErrorKind::NotInitialized, "{gone}");
    assert_eq!(gone.message, VeilidAPIError::NotInitialized.to_string());
}

/// Unsupported debug commands return text in Ok under the mock
/// (veilid_api/mock/debug.rs:80-84). Startup must reject that response.
#[tokio::test]
async fn startup_rejects_purge_error_text_and_shuts_down() {
    let name = "errors-purge";
    let mock = attach_mock(name, Arc::new(|_| {}))
        .await
        .expect("mock startup");
    let response = mock.debug("purge routes".into()).await.expect("mock reply");
    assert!(response.starts_with("unsupported under mock-api: 'purge routes'"));
    mock.shutdown().await;

    let Err(error) = RekindleNode::start(node_config(name)).await else {
        panic!("startup accepted the mock's unsupported purge response");
    };
    assert!(matches!(error, ProtocolError::RoutePurgeFailed(_)));
    assert_eq!(
        error.to_string(),
        "Could not clear saved Veilid routes before connecting to the network"
    );
    let api = attach_mock(name, Arc::new(|_| {}))
        .await
        .expect("failed startup released the node");
    api.shutdown().await;
}

/// Sends through `VeilidPorts`' message port: a live route delivers; the
/// mock's answer for a route it does not know is `InvalidTarget` "unknown
/// route" (`mock/app_messaging.rs:79-93`), which is our side, a `Send`
/// error that keeps the peer's route; a detach of a detached node is
/// success ("Not attached", mock `api.rs:453-460`, real
/// `attachment_manager/mod.rs:527-528`).
#[tokio::test]
async fn sends_and_detach_through_the_ports() {
    let (ready_tx, ready) = watch::channel(true);
    let (ports, _events) = VeilidPorts::start_with(
        profile(),
        Follow::shared(ready),
        Arc::new(|| 0),
        |callback| attach_mock("errors-ports", callback),
    )
    .await
    .expect("ports");
    let mut peer = start_node("errors-ports-peer").await;
    let blob = peer
        .api
        .new_custom_private_route(private_route_spec(RouteClass::General))
        .await
        .expect("route")
        .blob;

    let target = ports.routes.import(&blob).expect("import");
    ports
        .messages
        .send(&target, &profile(), b"hello".to_vec())
        .await
        .expect("a live route delivers");
    assert!(matches!(
        peer.next_event().await,
        rekindle_records::port::PortEvent::AppMessage { message, .. } if message == b"hello"
    ));

    let unknown = ports
        .messages
        .send(
            &PeerTarget::new(UNKNOWN_ROUTE.into()),
            &profile(),
            b"x".to_vec(),
        )
        .await
        .expect_err("unknown route");
    assert!(matches!(unknown, PortError::Send(_)), "{unknown:?}");

    let lifecycle = ports.lifecycle.as_ref().expect("a started node");
    lifecycle.detach().await.expect("detach");
    lifecycle.detach().await.expect("a detached node detaches");
    lifecycle.shutdown().await;
    drop(ready_tx);
}

/// `RouteUnusable` is only the peer's unresolved route: real veilid-core
/// answers it as `NoConnection` "could not get remote private route"
/// (`rpc_processor/destination.rs:369`, `rpc_processor/error.rs:49-51`).
/// The mock cannot produce it (its unresolved route is `InvalidTarget`,
/// `mock/app_messaging.rs:84-88`), so it is checked on the error itself.
#[test]
fn only_the_peers_unresolved_route_is_unusable() {
    assert!(peer_route_unusable(&VeilidAPIError::no_connection(
        "could not get remote private route"
    )));
    for ours in [
        VeilidAPIError::no_connection("no routing domain"),
        VeilidAPIError::invalid_target("unknown route"),
        // These are surfaced as Internal by stock RPC's pre-dispatch
        // route assembly and compile paths. The mock has no safety pool.
        VeilidAPIError::internal("Invalid target: route key does not exist"),
        VeilidAPIError::internal("Internal: safety route not in cache"),
        VeilidAPIError::timeout(),
    ] {
        assert!(!peer_route_unusable(&ours), "{ours}");
    }
}

#[test]
fn dht_reads_only_classify_exact_local_assembly_losses_as_retryable() {
    use rekindle_protocol::dht::backend::{dht_error, read_error};

    for message in [
        "Invalid target: route key does not exist",
        "Internal: route id does not exist",
        "Internal: safety route not in cache",
    ] {
        let stock = VeilidAPIError::internal(message);
        let mapped = read_error(&stock);
        assert_eq!(mapped.kind, DhtErrorKind::LocalRouteLost, "{stock}");
        assert_eq!(mapped.message, stock.to_string());
        assert!(matches!(to_port(&mapped), PortError::LocalRouteLost(_)));
        assert_eq!(dht_error(&stock).kind, DhtErrorKind::Internal);
    }
    let stock = VeilidAPIError::try_again("safety route id missing, try again later");
    assert_eq!(read_error(&stock).kind, DhtErrorKind::LocalRouteLost);
    assert_eq!(dht_error(&stock).kind, DhtErrorKind::TryAgain);

    let unrelated = VeilidAPIError::internal("Internal: route id does not exist in this record");
    assert!(matches!(
        to_port(&read_error(&unrelated)),
        PortError::Dht(_)
    ));
}
