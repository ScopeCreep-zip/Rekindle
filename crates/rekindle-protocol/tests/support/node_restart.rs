//! Native Veilid restart coverage. The isolated contract workspace enables
//! mock-api, which has no disk-backed route or DHT store.

use std::sync::Arc;

use serde_json::{json, Map, Value};
use veilid_core::bytes::Bytes;
use veilid_core::{
    api_startup, AttachmentState, BareRouteId, Crypto, DHTSchema, LatencyStats,
    OpenDHTRecordOptions, RouteId, Timestamp, TransferStatsDownUp, VeilidAPI, VeilidAPIError,
    VeilidConfig, CRYPTO_KIND_VLD0,
};

use super::{build_veilid_config, start_detached, VeilidStartupOptions};

const CONTENT: Bytes = Bytes::from_static(b"content");
const PAYLOAD: &[u8] = b"record before restart";

async fn stock_start(config: &VeilidConfig) -> VeilidAPI {
    api_startup(Arc::new(|_| {}), config.clone()).await.unwrap()
}

async fn seed_saved_routes(api: &VeilidAPI) -> [RouteId; 2] {
    // A packed NodeInfo for an undialed TCP hop at 192.0.2.1:5150.
    // Veilid stores peer info as (domain, node IDs, packed message, signatures)
    // and resolves the route's hop through the saved routing table on load.
    // See routing_table/types/peer_info.rs:369-383 and
    // routing_table/route_spec_store/route_set_spec_detail.rs:113-124.
    let node_info = hex::decode(concat!(
        "10235001080000111d0c111d1711390c11390c11390c1139171161071161070000",
        "510401010f30444c56400131010201ff010203040506070803090a0b0c0d0e0f10",
        "1112131415161718191a1b1c1d1e1f200f54554f520f504354700f345670695104",
        "01010f446369645001010f504354704001500101031e145001010f345670691001",
        "0b0102c05002051002",
    ))
    .unwrap();
    let hop = "VLD0:AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA";
    let now = Timestamp::now();
    let peer = json!({
        "node_ids": [hop],
        "time_added": now,
        "updated_since_last_network_change": true,
        "public_internet": {
            "peer_info": ["PublicInternet", [hop], node_info, []],
            "last_seen_our_node_info_ts": Timestamp::default(),
            "node_status": null,
        },
        "local_network": {
            "peer_info": null,
            "last_seen_our_node_info_ts": Timestamp::default(),
            "node_status": null,
        },
        "peer_stats": {},
        "rpc_stats": {
            "messages_sent": 1,
            "messages_rcvd": 1,
            "recent_lost_questions": 0,
            "last_question_ts": now,
            "last_seen_ts": now,
            "first_steady_answer_ts": now,
            "failed_to_send": 0,
            "unreachable": 0,
        },
        "per_sequence_ordering_stats": {},
        "per_transport_stats": {},
        "contact_method_failures": [],
        "last_sender_info": [],
        "state": "Unreliable",
    });
    api.open_table_db("routing_table", 2)
        .await
        .unwrap()
        .store(1, Bytes::from_static(b"fixture-hop"), json_bytes(&peer))
        .await
        .unwrap();

    let mut ids = Map::new();
    let mut details = Map::new();
    let routes = std::array::from_fn(|_| {
        let keys = Crypto::generate_keypair(CRYPTO_KIND_VLD0).unwrap();
        let key = keys.key();
        // Stock's ID for a one-key route set (route_allocate.rs:951-980).
        let hash = api
            .crypto()
            .unwrap()
            .get(CRYPTO_KIND_VLD0)
            .unwrap()
            .generate_hash(key.ref_value());
        let route = RouteId::new(CRYPTO_KIND_VLD0, BareRouteId::new(hash.ref_value()));
        ids.insert(key.to_string(), json!(route));
        details.insert(
            route.to_string(),
            json!({
                "route_set": { (key.to_string()): { "secret_key": keys.secret(), "hops": [hop] } },
                "directions": 3,
                "stability": "Reliable",
                "orderings": 1,
                "automatic": false,
                "stats": {
                    "created_ts": now,
                    "transfer": TransferStatsDownUp::default(),
                    "latency": LatencyStats::default(),
                },
            }),
        );
        route
    });
    api.open_table_db("RouteSpecStore", 1)
        .await
        .unwrap()
        .store(
            0,
            CONTENT,
            json_bytes(&json!({ "id_by_key": ids, "details": details })),
        )
        .await
        .unwrap();
    routes
}

fn json_bytes(value: &Value) -> Bytes {
    serde_json::to_vec(value).unwrap().into()
}

async fn route_is_allocated(api: &VeilidAPI, route: &RouteId) -> bool {
    let list = api.debug("route list".into()).await.unwrap();
    assert!(list.starts_with("Allocated Routes: (count = "), "{list}");
    list.lines()
        .any(|line| line.starts_with(&format!("{route}: ")))
}

#[tokio::test]
async fn stock_purge_routes_confirms_success_and_preserves_local_dht_value() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = build_veilid_config(
        "rekindle-stock-purge",
        "stock-purge",
        dir.path().to_str().unwrap(),
        &VeilidStartupOptions::default(),
    );
    config.network.routing_table.bootstrap.clear();

    let api = stock_start(&config).await;
    assert_eq!(
        api.get_state().await.unwrap().attachment.state,
        AttachmentState::Detached
    );
    let ctx = api.routing_context().unwrap();
    let record = ctx
        .create_dht_record(CRYPTO_KIND_VLD0, DHTSchema::dflt(1).unwrap(), None)
        .await
        .unwrap();
    assert_eq!(
        ctx.set_dht_value(record.key(), 0, PAYLOAD.to_vec(), None)
            .await
            .unwrap(),
        None
    );
    ctx.close_dht_record(record.key()).await.unwrap();

    assert_eq!(
        api.debug("purge routes".into()).await.unwrap(),
        "Routes purged"
    );

    let opened = ctx
        .open_dht_record(
            record.key(),
            None,
            Some(OpenDHTRecordOptions {
                rehydrate: Some(false),
            }),
        )
        .await
        .unwrap();
    assert_eq!(opened.owner(), record.owner());
    assert_eq!(
        ctx.get_dht_value(record.key(), 0, false)
            .await
            .unwrap()
            .unwrap()
            .data(),
        PAYLOAD
    );
    api.shutdown().await;
}

#[tokio::test]
async fn restart_purges_released_routes_before_attach_and_keeps_dht_values() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = build_veilid_config(
        "rekindle-route-restart",
        "route-restart",
        dir.path().to_str().unwrap(),
        &VeilidStartupOptions::default(),
    );
    config.network.routing_table.bootstrap.clear();

    let initial = stock_start(&config).await;
    let ctx = initial.routing_context().unwrap();
    let record = ctx
        .create_dht_record(CRYPTO_KIND_VLD0, DHTSchema::dflt(1).unwrap(), None)
        .await
        .unwrap();
    assert_eq!(
        ctx.set_dht_value(record.key(), 0, PAYLOAD.to_vec(), None)
            .await
            .unwrap(),
        None
    );
    // Let stock initialize both tables before seeding the route fixture.
    initial.shutdown().await;
    let seed = stock_start(&config).await;
    let [route, spare] = seed_saved_routes(&seed).await;
    seed.shutdown().await;

    // Releasing a different route dirties the table. On shutdown stock
    // saves the route under test in its native format.
    let staged = stock_start(&config).await;
    assert!(
        route_is_allocated(&staged, &route).await,
        "fixture route loaded"
    );
    staged.release_private_route(spare).unwrap();
    staged.shutdown().await;

    let released = stock_start(&config).await;
    assert!(
        route_is_allocated(&released, &route).await,
        "fixture route loaded"
    );
    let table = released.open_table_db("RouteSpecStore", 1).await.unwrap();
    let saved = table.load(0, CONTENT).await.unwrap().unwrap();
    released.release_private_route(route.clone()).unwrap();
    assert!(!route_is_allocated(&released, &route).await);
    assert_eq!(table.load(0, CONTENT).await.unwrap(), Some(saved.clone()));
    // The bytes still on disk when release returned are the crash snapshot.
    drop(table);
    released.shutdown().await;

    let restored_snapshot = stock_start(&config).await;
    assert!(!route_is_allocated(&restored_snapshot, &route).await);
    restored_snapshot
        .open_table_db("RouteSpecStore", 1)
        .await
        .unwrap()
        .store(0, CONTENT, saved)
        .await
        .unwrap();
    restored_snapshot.shutdown().await;

    let stock = stock_start(&config).await;
    assert!(
        route_is_allocated(&stock, &route).await,
        "stock reload resurrects the released route"
    );
    stock.shutdown().await;

    let cleaned = start_detached(config.clone(), Arc::new(|_| {}))
        .await
        .unwrap();
    assert_eq!(
        cleaned.get_state().await.unwrap().attachment.state,
        AttachmentState::Detached
    );
    assert!(
        !route_is_allocated(&cleaned, &route).await,
        "the resurrected route must be gone before attach"
    );
    assert!(matches!(
        cleaned.release_private_route(route.clone()),
        Err(VeilidAPIError::InvalidArgument { .. })
    ));
    let ctx = cleaned.routing_context().unwrap();
    let opened = ctx
        .open_dht_record(
            record.key(),
            None,
            Some(OpenDHTRecordOptions {
                rehydrate: Some(false),
            }),
        )
        .await
        .unwrap();
    assert_eq!(opened.owner(), record.owner());
    assert_eq!(
        ctx.get_dht_value(record.key(), 0, false)
            .await
            .unwrap()
            .unwrap()
            .data(),
        PAYLOAD
    );
    cleaned.shutdown().await;

    let stock_again = stock_start(&config).await;
    assert!(
        !route_is_allocated(&stock_again, &route).await,
        "the purge was saved"
    );
    stock_again.shutdown().await;
}
