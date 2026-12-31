//! The one `VeilidConfig` builder for both node-startup tracks.
//!
//! `RekindleNode::start` (Tauri host) and `TransportNode::start`
//! (daemon/CLI, `rekindle-transport`) used to build near-identical
//! `VeilidConfig` blocks independently, each carrying its own copy of the
//! upstream-workaround comments — and drifting. The tuning knobs are
//! plain data ([`VeilidStartupOptions`], Tier 1); this module owns the
//! only translation of them into `veilid_core::VeilidConfig`.

use std::time::Duration;

pub use rekindle_types::config::VeilidStartupOptions;
use veilid_core::VeilidConfig;

/// Veilid's per-call timeout: `max(get_value, set_value, resolve_node,
/// 2 × rpc)` under the internal timeout defaults. The startup config
/// keeps those timeouts and Veilid's default maximum route depth of four.
/// It is not an upper bound on a DHT call: before consensus a fanout's
/// deadline moves to a full timeout past its last accepting node
/// (0.5.8 `rpc_processor/fanout/fanout_call.rs:809-826`), plus the operation-gate
/// and record-lock waits. There is no cancellation API (veilid issue #516).
pub const LONGEST_VEILID_CALL: Duration = Duration::from_secs(10);

// Stock 0.5.8 counts readiness in separate safe/unsafe depth buckets.
// Two produces depths 2 and 4; four collapses both and starves the unsafe bucket.
const POOL_DEFAULT_HOP_COUNT: u8 = 2;

/// Build the Veilid startup config from plain-data options.
///
/// - `program_name`: application namespace on the Veilid network.
/// - `qualifier`: passed to `VeilidConfig::new()` (e.g. "rekindle" or
///   "rekindle-server").
/// - `storage_dir`: base directory for Veilid's protected/table/block
///   stores.
pub fn build_veilid_config(
    program_name: &str,
    qualifier: &str,
    storage_dir: &str,
    opts: &VeilidStartupOptions,
) -> VeilidConfig {
    let mut vc = VeilidConfig::new(
        program_name,
        "com", // organization
        qualifier,
        Some(storage_dir), // storage_directory override
        None,              // config_directory (use default)
    );

    // ProtectedStore mode. Defaults to file-backed (insecure) storage:
    // veilid-core 0.5.3's keyring-manager 0.7.1 reached secret-service's
    // BLOCKING zbus API on Linux and panicked inside our Tokio runtime
    // ("cannot start a runtime from within a runtime") before any
    // fallback could run. 0.5.8 pins keyring-manager =0.10.0
    // (veilid-core/Cargo.toml:194), UNTESTED against that panic — retest
    // protocol in
    // docs/contributor/veilid-0.5.7-migration-plan.md §2.3. Low stakes:
    // this store only guards Veilid's own node/route secrets (they live
    // in `storage_dir` regardless); user identity keys are in the
    // SQLCipher vault.
    vc.protected_store.allow_insecure_fallback = opts.allow_insecure_fallback;
    vc.protected_store.always_use_insecure_storage = opts.always_use_insecure_storage;

    // UPnP/IGD automatic port mapping. Defaults off; without it a NAT'd
    // node degrades gracefully to inbound relays via VICE. History and
    // the flip protocol: docs/contributor/veilid-0.5.7-gap-audit.md §1.1
    // (the 0.5.3-era panic is gone since 0.5.7, but the
    // restart-on-IGD-failure loop is not: 0.5.8
    // `network/native/tasks/upnp_task.rs:21-28`; the original failure was
    // never conclusively diagnosed — flip only under attachment-flap
    // monitoring). Note: Veilid silently disables UPnP whenever
    // `privacy.require_inbound_relay` is set (0.5.8
    // `network_manager/network/native/mod.rs:1367-1370`).
    vc.network.upnp = opts.upnp;

    vc.network.rpc.default_route_hop_count = POOL_DEFAULT_HOP_COUNT;

    // Global DHT concurrency ceiling (0.5.4+). Upstream default is 16;
    // the per-subsystem semaphores stay as fairness limits beneath it.
    vc.network.dht.max_concurrent_operations = opts.max_concurrent_dht_operations;

    // Records stored on behalf of other nodes. veilid-server's node value
    // rather than the embedded 128, so the byte cap is what binds and
    // eviction runs through the record index's size accounting
    // (`VeilidStartupOptions::remote_max_records`).
    vc.network.dht.remote_max_records = opts.remote_max_records;

    // App nodes do not serve the DHT (plan C7.10). A node that comes and
    // goes holds values that vanish with it and drag consensus down: upstream
    // wants DHTV counted only once a node's peer info is old enough (veilid
    // #492), and VeilidChat disables it on its nodes until then
    // (`veilid_support/lib/src/config.dart:230-234`). Disabled, the node
    // answers others' get/set/inspect/watch with "dht is not available"
    // (0.5.8 `rpc_get_value.rs:191-198` and siblings) and fanouts skip it; our own
    // DHT calls fan out to DHTV nodes as before, and the keepalive's
    // rehydrate is an outbound set (`rehydrate.rs:318-330`), so mutual aid is
    // unchanged. It also stops this node caching others' records, whose
    // reads a caching node can observe (veilid #319). Not a knob: no app
    // node should serve until #492 lands.
    vc.capabilities.disable = vec![veilid_core::VEILID_CAPABILITY_DHT];

    // A private network is one by its key: nodes with another key, the
    // public network's with none among them, cannot read each other. It is
    // joined from the records alone, and nothing of the public network's is
    // asked. They come from this config and are not signed, so the public
    // network's signing keys go too: with one, only signed records are taken
    // (0.5.8 `network_manager/bootstrap/mod.rs:77-91`).
    if let Some(private) = &opts.private_network {
        vc.network.network_key_password = Some(private.key.clone());
        let table = &mut vc.network.routing_table;
        table.bootstrap = Vec::new();
        table.bootstrap_keys = Vec::new();
        table
            .bootstrap_records
            .clone_from(&private.bootstrap_records);
    }

    // While attached, keep a hidden app from being throttled (plan VU
    // decision 5): Veilid holds a foreground guard while the node is not
    // Detached (0.5.8 `attachment_manager/mod.rs:603-620`; on macOS
    // `beginActivityWithOptions(UserInitiatedAllowingIdleSystemSleep)`,
    // veilid-tools `app_lifecycle/macos.rs:65-66`). Without it a hidden tray
    // app is App-Napped, its ticks stall and Veilid re-sends its attachment
    // after every stall (synthesis #6, #13). Pinned, not left to a default.
    vc.attachment.app_lifecycle.prefer_foreground = true;

    vc
}

#[cfg(test)]
#[path = "veilid_config_tests.rs"]
mod tests;
