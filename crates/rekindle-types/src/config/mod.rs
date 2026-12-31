//! Transport configuration: the `[network]` section of `config.toml`.
//!
//! [`TransportConfig`] is both the transport's runtime configuration and
//! the user-facing `[network]` schema (snake_case keys, unknown keys
//! rejected), so the file format and the node agree by construction.
//! `rekindled` loads it (`user::UserConfig`) and adds its storage
//! directory; `rekindle config validate` and the TUI read the same types.

pub mod user;

use serde::{Deserialize, Serialize};

/// Minimum receive-route depth.
pub const ANONYMITY_HOP_FLOOR: u8 = 3;

/// General, Media and relay-offer receive routes.
pub const RECEIVE_ROUTE_HOP_COUNT: u8 = ANONYMITY_HOP_FLOOR;

/// Veilid 0.5.8 caps routes at four hops (veilid_config.rs).
/// Ordinary safety selection matches the depth exactly, so three-hop
/// receive routes stay out of the pool after a peer-info change.
pub const SAFETY_ROUTE_HOP_COUNT: u8 = 4;

/// Percent of `rpc.timeout_ms` Veilid allows per route hop past those the
/// base timeout covers (`ROUTE_HOP_ALLOWANCE_PERCENT`, veilid-core 0.5.8
/// `rpc_processor/mod.rs:102`).
const ROUTE_HOP_ALLOWANCE_PERCENT: u64 = 10;

/// Route hops the base RPC timeout already covers
/// (`ROUTE_HOPS_IN_BASE_TIMEOUT`, `rpc_processor/mod.rs:104`).
const ROUTE_HOPS_IN_BASE_TIMEOUT: u64 = 4;

/// Veilid's wait for one answer at the configured safety depth: `routed_timeout(timeout, 2 * hops)`
/// (`get_safety_selection_timeout`, veilid-core 0.5.8
/// `rpc_processor/mod.rs:1985-1994`), which is `rpc.timeout_ms`
/// (`crate::message::CALL_TIMEOUT_MS`) plus 10% of it for each effective hop (twice the
/// safety route's) above four (`routed_timeout`, `:109-117`). At our 5 s
/// timeout that is 500 ms a hop: Rekindle's four-hop safety route has a
/// seven-second reply wait.
#[must_use]
pub const fn answer_wait() -> std::time::Duration {
    std::time::Duration::from_millis(answer_wait_ms())
}

const fn answer_wait_ms() -> u64 {
    let hops = SAFETY_ROUTE_HOP_COUNT as u64;
    let excess = (2 * hops).saturating_sub(ROUTE_HOPS_IN_BASE_TIMEOUT);
    let allowance = crate::message::CALL_TIMEOUT_MS * ROUTE_HOP_ALLOWANCE_PERCENT / 100;
    crate::message::CALL_TIMEOUT_MS + allowance * excess
}

/// Allow outstanding calls to answer on a retired receive route.
pub const RETIRED_ROUTE_DRAIN: std::time::Duration =
    std::time::Duration::from_millis(2 * answer_wait_ms());

/// How long a session's scope gets to stop at logout, lock or exit before
/// its stragglers are aborted (`evidence/c4-live-findings.md` L1). Only
/// tasks that make no Veilid call directly may be aborted: the DHT work of
/// a session task is record-pool calls, which run on the pool's scope, are
/// released by its drain and are never aborted (an abort mid-commit wedges
/// Veilid's record store; plan C7.6g, C7.6j).
pub const SESSION_STOP_DEADLINE: std::time::Duration = std::time::Duration::from_secs(12);

/// How long a client waits for the answer to a request that waits on
/// Veilid network I/O (a community create, a send, an invite create).
pub const NETWORK_COMMAND_DEADLINE: std::time::Duration = std::time::Duration::from_secs(180);

/// How long the Host waits on the network inside such a request before it
/// answers: the client's deadline less a session's stop deadline, so the
/// answer (a "not yet published" refusal included) reaches the client
/// before it gives up.
pub const NETWORK_ANSWER_DEADLINE: std::time::Duration =
    NETWORK_COMMAND_DEADLINE.saturating_sub(SESSION_STOP_DEADLINE);

/// How long a governance command waits for its op's first attempt before
/// it answers `Pending` (plan E3.2 S6b, RV4 review M2): the per-attempt send
/// timeout of Matrix's local echo (matrix-rust-sdk, research batch 9 AK).
/// The op is applied, gossiped and queued by then, so the answer is a
/// success either way; no existing deadline is this bound (`CALL_TIMEOUT_MS`
/// is one RPC, `NETWORK_ANSWER_DEADLINE` the whole command budget).
pub const GOVERNANCE_ANSWER_BOUND: std::time::Duration = std::time::Duration::from_secs(30);

/// How long a quit's or logout's voice leave waits for its one hand-off to
/// Veilid (the direct copy to the channel's peers and the mesh copy, at
/// once) before it is cut and logged. It bounds the sends alone, from when
/// they start: taking the transport's lock comes before it, and the channel
/// session's cleanup runs beside it, bounded only by the session end's own
/// wait. A cut schedules no retry; a route re-resolved inside the window
/// may still be tried there. The Leave button's leave is not cut (the
/// session is not closing). It comes from the session end's budget, not
/// from Veilid: the shell waits 3 s for calls and voice to be left (plan
/// C7.27), and stopping voice and the presence row follow the leave inside
/// that wait. A first hop slower than this is cut although our own bound on
/// one `app_message` is 5 s ([`crate::message::CALL_TIMEOUT_MS`], Veilid's
/// `network.rpc.timeout_ms`): a quitting app does not wait on it, and the
/// quit's Offline beat follows.
pub const VOICE_LEAVE_HANDOFF: std::time::Duration = std::time::Duration::from_secs(2);

/// Top-level transport configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransportConfig {
    /// Base storage directory for Veilid persistent state. Set by the host
    /// from its data root, never read from the config file.
    #[serde(skip)]
    pub storage_dir: String,

    /// Application namespace on the Veilid network.
    #[serde(default = "default_namespace")]
    pub namespace: String,

    /// Per-data-class safety routing parameters.
    #[serde(default)]
    pub safety: SafetyConfig,

    /// Maximum retry attempts for failed DHT writes.
    #[serde(default = "default_dht_write_retries")]
    pub dht_write_retries: u32,

    /// Cadence in seconds of the attached-but-routeless watchdog.
    /// Routes are event-driven (healed on `RouteChange` death), never
    /// rotated on a timer — this only backstops missed heals.
    #[serde(default = "default_route_watchdog_secs")]
    pub route_watchdog_secs: u64,

    /// TTL in seconds for cached imported routes before re-import.
    #[serde(default = "default_route_cache_ttl_secs")]
    pub route_cache_ttl_secs: u64,

    /// Circuit breaker: consecutive failures before tripping.
    #[serde(default = "default_circuit_breaker_threshold")]
    pub circuit_breaker_threshold: u32,

    /// Circuit breaker: cooldown period in seconds after tripping.
    #[serde(default = "default_circuit_breaker_cooldown_secs")]
    pub circuit_breaker_cooldown_secs: u64,

    /// Gossip dedup cache capacity (number of entries).
    #[serde(default = "default_dedup_cache_capacity")]
    pub dedup_cache_capacity: usize,

    /// Gossip message TTL (max forwarding hops).
    #[serde(default = "default_gossip_ttl")]
    pub gossip_ttl: u8,

    /// Allow Veilid to fall back to its encrypted file-based protected store
    /// when the OS Secret Service (dbus org.freedesktop.secrets) is unavailable.
    ///
    /// Default: false. Set to true in environments without gnome-keyring or
    /// kwallet (containers, headless servers, CI).
    #[serde(default)]
    pub allow_insecure_protected_store: bool,

    /// Veilid node startup tuning (UPnP, DHT concurrency, route hops,
    /// protected-store mode). Shared by both node-startup tracks.
    #[serde(default)]
    pub veilid: VeilidStartupOptions,
}

/// Veilid node startup tuning knobs — the plain-data half of the shared
/// `build_veilid_config()` builder (`rekindle-protocol`), used by both
/// node-startup tracks (`RekindleNode` in the Tauri host,
/// `TransportNode` in the daemon/CLI). Deliberately contains no
/// `veilid_core` types so it can live at Tier 1.
///
/// Every default preserves pre-0.5.7-upgrade behavior; flipping any of
/// these is gated on the live-measurement protocols in
/// `docs/contributor/veilid-0.5.7-migration-plan.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VeilidStartupOptions {
    /// Enable UPnP/IGD automatic port mapping.
    ///
    /// Default `false`. The 0.5.3-era panic that motivated disabling it is
    /// gone since 0.5.7, but the restart-on-IGD-failure loop is not (0.5.8:
    /// a failed mapping renew sets `network_needs_restart`,
    /// `network_manager/network/native/tasks/upnp_task.rs:21-28`), and the
    /// original failure was never conclusively diagnosed — see
    /// `docs/contributor/veilid-0.5.7-gap-audit.md` §1.1. Flip only under
    /// attachment-flap monitoring.
    #[serde(default)]
    pub upnp: bool,

    /// Always use file-backed (insecure) storage for Veilid's
    /// ProtectedStore instead of the OS keyring.
    ///
    /// Default `true`: keyring-manager 0.7.1 panicked on Linux
    /// (blocking zbus inside our Tokio runtime). 0.5.8 pins
    /// keyring-manager `=0.10.0` (`veilid-core/Cargo.toml:194`), which is
    /// UNTESTED against that panic — see
    /// migration-plan §2.3 for the retest protocol. Low stakes either
    /// way: this store only guards Veilid's own node/route secrets; user
    /// identity keys live in the SQLCipher vault.
    #[serde(default = "default_true")]
    pub always_use_insecure_storage: bool,

    /// Allow falling back to insecure ProtectedStore storage when the OS
    /// keyring is unavailable. Only meaningful once
    /// `always_use_insecure_storage` is `false`.
    #[serde(default)]
    pub allow_insecure_fallback: bool,

    /// Ceiling on concurrent DHT network operations in flight
    /// (`network.dht.max_concurrent_operations`, added in veilid 0.5.4).
    ///
    /// Default `16` — upstream's own default. This is the global
    /// backpressure ceiling; the per-subsystem semaphores
    /// (`SCAN_PARALLELISM`, `OPEN_PARALLELISM`, …) remain as fairness
    /// limits underneath it.
    #[serde(default = "default_max_concurrent_dht_operations")]
    pub max_concurrent_dht_operations: u32,

    /// Most DHT records this node stores on behalf of other nodes
    /// (`network.dht.remote_max_records`).
    ///
    /// Default `65536`, veilid-server's value for a node that serves the
    /// network; veilid-core's embedded default is 128. Every Veilid app is
    /// also a storage node (developer book, "Configuring Veilid
    /// Applications"), and record survival depends on the nodes nearest a
    /// key holding it. At 128 the count cap binds long before
    /// `remote_max_storage_space_mb` (256 MB). veilid-core 0.5.7's
    /// `make_room_for_record` made room by bytes only, so each record past
    /// 128 was evicted by the LRU cache itself and logged as
    /// `RecordIndex(remote): Consistency failure, not enough room made`
    /// (verified against 0.5.7's record-index tests;
    /// `evidence/veilid-remote-store-limits.md`). 0.5.8 also makes room by
    /// count (`storage_manager/record_store/record_store_inner/record_index.rs:1724-1739`),
    /// so the failure is gone, but at 128 records the count cap would still
    /// bind long before the byte cap; with it out of reach, eviction runs
    /// through the byte accounting as designed.
    ///
    /// While app nodes disable DHTV (plan C7.10, until veilid #492) this
    /// node stores no records for others, so the cap is not reached; it
    /// applies again the moment serving is re-enabled.
    #[serde(default = "default_remote_max_records")]
    pub remote_max_records: u32,

    /// A private Veilid network to join in place of the public one, as the
    /// Docker harness does. Its nodes and the public network's cannot talk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_network: Option<PrivateNetwork>,
}

/// A Veilid network of its own: whoever holds the key is in it (Veilid's
/// `dev-setup/dev-network-setup.md`). Both parts or neither, so that a node
/// meant for one never joins the public network.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivateNetwork {
    /// The nodes it is joined through, as Veilid writes a bootstrap record
    /// (`0|0|VLD0:<public key>|<address>|T5150,U5150`): each by its key, so
    /// that nobody else can answer for it. An address and no name, which
    /// would be looked up outside of the network.
    pub bootstrap_records: Vec<String>,
    /// The password its network key is made of.
    pub key: String,
}

/// Without the key.
impl std::fmt::Debug for PrivateNetwork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrivateNetwork")
            .field("bootstrap_records", &self.bootstrap_records)
            .finish_non_exhaustive()
    }
}

impl PrivateNetwork {
    fn validate(&self) -> Result<(), user::ConfigError> {
        use user::ConfigError as E;
        let is_record = |record: &String| match record.split('|').collect::<Vec<_>>()[..] {
            ["0", envelopes, key, address, ports] => {
                !envelopes.is_empty()
                    && !key.is_empty()
                    && address.parse::<std::net::IpAddr>().is_ok()
                    && !ports.is_empty()
            }
            _ => false,
        };
        if self.bootstrap_records.is_empty() || !self.bootstrap_records.iter().all(is_record) {
            return Err(E::new(
                "network.veilid.private_network.bootstrap_records",
                "one or more of 0|ENVELOPES|PUBLIC KEY|ADDRESS|PORTS",
            ));
        }
        if self.key.is_empty() {
            return Err(E::new("network.veilid.private_network.key", "not empty"));
        }
        Ok(())
    }
}

impl Default for VeilidStartupOptions {
    fn default() -> Self {
        Self {
            upnp: false,
            always_use_insecure_storage: true,
            allow_insecure_fallback: false,
            max_concurrent_dht_operations: default_max_concurrent_dht_operations(),
            remote_max_records: default_remote_max_records(),
            private_network: None,
        }
    }
}

/// Per-data-class safety routing configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SafetyConfig {
    /// Safety profile for text messages (DM + community gossip).
    #[serde(default = "SafetyProfile::default_text")]
    pub text: SafetyProfile,

    /// Safety profile for voice packets.
    #[serde(default = "SafetyProfile::default_voice")]
    pub voice: SafetyProfile,

    /// Safety profile for DHT record operations.
    #[serde(default = "SafetyProfile::default_dht")]
    pub dht: SafetyProfile,

    /// Safety profile for RPC calls (bootstrap, MEK transfer, sync).
    #[serde(default = "SafetyProfile::default_rpc")]
    pub rpc: SafetyProfile,
}

/// Privacy/performance parameters for a single data class.
///
/// Every class routes through a Veilid **safety route** (sender hidden
/// behind an ephemeral route id) at the uniform [`SAFETY_ROUTE_HOP_COUNT`].
/// Classes differ only in `stability`/`sequencing` (latency/ordering
/// knobs) — never in anonymity. Voice keeps `LowLatency` stability, the
/// lowest-latency variant at that same depth.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SafetyProfile {
    /// Prefer connection reliability or low latency.
    #[serde(default)]
    pub stability: StabilityPreference,

    /// Message ordering preference.
    #[serde(default)]
    pub sequencing: SequencingPreference,
}

/// Stability preference -- maps to Veilid's `Stability` enum internally.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StabilityPreference {
    /// Prefer low latency over reliability (may drop packets).
    LowLatency,
    /// Prefer reliable delivery (default).
    #[default]
    Reliable,
}

/// Sequencing preference -- maps to Veilid's `Sequencing` enum internally.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SequencingPreference {
    /// No ordering guarantee: Veilid's `PreferUnordered` (UDP first).
    NoPreference,
    /// Prefer ordered delivery (default).
    #[default]
    PreferOrdered,
    /// Require strict ordering (may fail if not achievable).
    EnsureOrdered,
}

impl SafetyProfile {
    pub fn default_text() -> Self {
        Self {
            stability: StabilityPreference::Reliable,
            sequencing: SequencingPreference::PreferOrdered,
        }
    }

    pub fn default_voice() -> Self {
        Self {
            stability: StabilityPreference::LowLatency,
            sequencing: SequencingPreference::NoPreference,
        }
    }

    pub fn default_dht() -> Self {
        Self {
            stability: StabilityPreference::Reliable,
            sequencing: SequencingPreference::PreferOrdered,
        }
    }

    pub fn default_rpc() -> Self {
        Self {
            stability: StabilityPreference::Reliable,
            sequencing: SequencingPreference::EnsureOrdered,
        }
    }
}

impl Default for SafetyConfig {
    fn default() -> Self {
        Self {
            text: SafetyProfile::default_text(),
            voice: SafetyProfile::default_voice(),
            dht: SafetyProfile::default_dht(),
            rpc: SafetyProfile::default_rpc(),
        }
    }
}

impl SafetyConfig {
    /// The profile `class` is sent under: the one class-to-profile lookup
    /// (one row per [`crate::message::MessageClass`], no other table).
    #[must_use]
    pub fn for_class(&self, class: crate::message::MessageClass) -> &SafetyProfile {
        use crate::message::MessageClass;
        match class {
            MessageClass::Text => &self.text,
            MessageClass::Voice => &self.voice,
            MessageClass::Rpc => &self.rpc,
            MessageClass::Dht => &self.dht,
        }
    }
}

impl Default for TransportConfig {
    fn default() -> Self {
        Self {
            storage_dir: "~/.rekindle".into(),
            namespace: default_namespace(),
            safety: SafetyConfig::default(),
            dht_write_retries: default_dht_write_retries(),
            route_watchdog_secs: default_route_watchdog_secs(),
            route_cache_ttl_secs: default_route_cache_ttl_secs(),
            circuit_breaker_threshold: default_circuit_breaker_threshold(),
            circuit_breaker_cooldown_secs: default_circuit_breaker_cooldown_secs(),
            dedup_cache_capacity: default_dedup_cache_capacity(),
            gossip_ttl: default_gossip_ttl(),
            allow_insecure_protected_store: false,
            veilid: VeilidStartupOptions::default(),
        }
    }
}

fn default_namespace() -> String {
    "rekindle".into()
}
fn default_true() -> bool {
    true
}
fn default_remote_max_records() -> u32 {
    65_536
}

/// Maximum concurrent DHT operations admitted by an app node.
pub const APP_DHT_CONCURRENCY: u32 = 4;

fn default_max_concurrent_dht_operations() -> u32 {
    16
}
fn default_dht_write_retries() -> u32 {
    3
}
fn default_route_watchdog_secs() -> u64 {
    30
}
/// How long a peer's route blob is trusted before it is fetched again: the
/// one peer-route cache's age (plan E2.1; `rekindle_route::lifecycle::
/// PEER_ROUTE_CACHE_MAX_AGE`). A route that dies sooner is dropped when a
/// send to it fails, or when Veilid reports it dead.
fn default_route_cache_ttl_secs() -> u64 {
    900
}
fn default_circuit_breaker_threshold() -> u32 {
    3
}
fn default_circuit_breaker_cooldown_secs() -> u64 {
    45
}
fn default_dedup_cache_capacity() -> usize {
    2048
}
fn default_gossip_ttl() -> u8 {
    5
}

impl TransportConfig {
    /// Check the constraints serde cannot express. A value below the
    /// anonymity floor is refused rather than clamped, so the file says
    /// what the node does.
    ///
    /// # Errors
    /// The first violated constraint, naming its `network.` key.
    pub fn validate(&self) -> Result<(), user::ConfigError> {
        use user::ConfigError as E;
        if self.namespace.is_empty()
            || self.namespace.len() > 64
            || !self
                .namespace
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(E::new(
                "network.namespace",
                "1-64 characters from [A-Za-z0-9_-]",
            ));
        }
        if !(1..=10).contains(&self.gossip_ttl) {
            return Err(E::new("network.gossip_ttl", "1-10"));
        }
        for (key, value) in [
            (
                "network.circuit_breaker_threshold",
                u64::from(self.circuit_breaker_threshold),
            ),
            ("network.route_watchdog_secs", self.route_watchdog_secs),
            ("network.route_cache_ttl_secs", self.route_cache_ttl_secs),
            (
                "network.dedup_cache_capacity",
                self.dedup_cache_capacity as u64,
            ),
            (
                "network.veilid.remote_max_records",
                u64::from(self.veilid.remote_max_records),
            ),
        ] {
            if value == 0 {
                return Err(E::new(key, "greater than 0"));
            }
        }
        if self.veilid.max_concurrent_dht_operations == 0 {
            return Err(E::new(
                "network.veilid.max_concurrent_dht_operations",
                "greater than 0",
            ));
        }
        self.veilid
            .private_network
            .as_ref()
            .map_or(Ok(()), PrivateNetwork::validate)
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
