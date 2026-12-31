use super::*;

/// The outbox's DM retry floor counts one Veilid call (finding 49).
#[test]
fn the_call_timeout_is_veilids_rpc_timeout() {
    let net = veilid_core::VeilidConfigInternal::default().network;
    assert_eq!(
        u64::from(net.rpc.timeout_ms),
        rekindle_types::message::CALL_TIMEOUT_MS
    );
}

#[test]
fn longest_call_matches_veilid_defaults() {
    let net = veilid_core::VeilidConfigInternal::default().network;
    let longest_ms = [
        net.dht.get_value_timeout_ms,
        net.dht.set_value_timeout_ms,
        net.dht.resolve_node_timeout_ms,
        2 * net.rpc.timeout_ms,
    ]
    .into_iter()
    .max()
    .unwrap_or_default();
    assert_eq!(
        LONGEST_VEILID_CALL,
        Duration::from_millis(u64::from(longest_ms))
    );
    assert!(rekindle_types::config::SESSION_STOP_DEADLINE > LONGEST_VEILID_CALL);
}

#[test]
fn defaults_preserve_pre_upgrade_behavior() {
    let opts = VeilidStartupOptions::default();
    let vc = build_veilid_config("rekindle", "rekindle", "/tmp/x", &opts);
    assert!(!vc.network.upnp, "UPnP stays off by default");
    assert!(
        vc.attachment.app_lifecycle.prefer_foreground,
        "a hidden app keeps its foreground guard while attached"
    );
    assert!(
        !vc.network.routing_table.serve_direct_bootstrap,
        "an app node does not serve its peer set"
    );
    assert!(vc.protected_store.always_use_insecure_storage);
    assert!(!vc.protected_store.allow_insecure_fallback);
    assert_eq!(
        vc.network.rpc.default_route_hop_count, 2,
        "stock Veilid maintains separate two- and four-hop safety cells"
    );
    assert_eq!(vc.internal().network.rpc.max_route_hop_count, 4);
    assert_eq!(vc.network.dht.max_concurrent_operations, 16);
    assert_eq!(vc.network.dht.remote_max_records, 65_536);
    assert_eq!(
        vc.capabilities.disable,
        vec![veilid_core::VEILID_CAPABILITY_DHT],
        "app nodes do not serve the DHT"
    );
    assert_eq!(vc.program_name, "rekindle");
}

#[test]
fn options_flow_through() {
    let opts = VeilidStartupOptions {
        upnp: true,
        always_use_insecure_storage: false,
        allow_insecure_fallback: true,
        max_concurrent_dht_operations: 32,
        remote_max_records: 1_000,
        private_network: None,
    };
    let vc = build_veilid_config("ns", "q", "/tmp/y", &opts);
    assert!(vc.network.upnp);
    assert!(!vc.protected_store.always_use_insecure_storage);
    assert!(vc.protected_store.allow_insecure_fallback);
    assert_eq!(
        vc.network.rpc.default_route_hop_count, 2,
        "startup options cannot change pool depth"
    );
    assert_eq!(vc.network.dht.max_concurrent_operations, 32);
    assert_eq!(vc.network.dht.remote_max_records, 1_000);
}

#[test]
fn a_private_network_replaces_the_public_one() {
    let public = build_veilid_config("ns", "q", "/tmp/y", &VeilidStartupOptions::default());
    let ours = &public.network.routing_table;
    assert_eq!(public.network.network_key_password, None);
    assert!(!ours.bootstrap.is_empty() && !ours.bootstrap_keys.is_empty());

    let records = vec!["0|0|VLD0:abc|11.77.0.10|T5150".to_owned()];
    let opts = VeilidStartupOptions {
        private_network: Some(rekindle_types::config::PrivateNetwork {
            bootstrap_records: records.clone(),
            key: "k3y".to_owned(),
        }),
        ..VeilidStartupOptions::default()
    };
    let private = build_veilid_config("ns", "q", "/tmp/y", &opts).network;
    assert_eq!(private.network_key_password.as_deref(), Some("k3y"));
    assert_eq!(private.routing_table.bootstrap_records, records);
    assert_eq!(private.routing_table.bootstrap, [] as [String; 0]);
    assert_eq!(
        private.routing_table.bootstrap_keys,
        [] as [veilid_core::PublicKey; 0]
    );
}
