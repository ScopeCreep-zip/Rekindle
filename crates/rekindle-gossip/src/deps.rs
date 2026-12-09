//! Phase 20 REDO — `GossipDeps` composite trait and supporting DTOs.
//!
//! The `mesh_broadcast` orchestrators are parameterised over this
//! trait so the crate stays free of `veilid-core`, `tauri`, and
//! `rusqlite` while still performing the full gossip pipeline
//! (sign + dedup + lamport-bump + peer-select + supervised fan-out
//! with route re-resolution on failure).

use std::collections::HashMap;

use async_trait::async_trait;
use rekindle_codec::community::envelope::SignedEnvelope;

/// One candidate peer in the gossip mesh.
#[derive(Debug, Clone)]
pub struct PeerInfo {
    pub pseudonym_key: String,
    pub route_blob: Vec<u8>,
}

/// Errors surfaced by the orchestrator's public entry points.
///
/// One error type for this crate, per the Rust API Guidelines
/// ("define a meaningful error type specific to your crate"). Tier 1's
/// `GossipError` is the shared vocabulary — broadcast failure, rate
/// limiting, envelope validity — and is wrapped rather than competing:
/// the same shape `rekindle-crypto`'s `CryptoError` uses for
/// `rekindle_types::error::CryptoError`.
///
/// Until now both were in scope in this crate at once — `broadcast.rs`
/// returned Tier 1's inside a `CommunityError`, `mesh_broadcast.rs`
/// returned this one, and `lib.rs` exported only this one. A caller
/// handling a gossip failure had to know which module it had called.
#[derive(Debug, thiserror::Error)]
pub enum GossipError {
    /// Broadcast failure, rate limiting, envelope validity — the
    /// conditions Tier 1 names for every gossip implementation.
    #[error(transparent)]
    Core(#[from] rekindle_types::error::GossipError),

    #[error("identity not unlocked")]
    IdentityNotLoaded,
    #[error("community not found: {0}")]
    CommunityNotFound(String),
    #[error("encode envelope: {0}")]
    EncodeFailed(#[from] rekindle_codec::CodecError),
}

/// Whether refreshing the peer's route can help this send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GossipSendError {
    #[error("peer route unavailable")]
    RouteUnavailable,
    #[error("gossip dispatch rejected")]
    Rejected,
}

/// Bag of operations the crate needs from its host. Implemented
/// in src-tauri by `GossipAdapter` against the live `AppState` +
/// `AppHandle` + `Db`.
#[async_trait]
pub trait GossipDeps: Send + Sync + 'static {
    // === Identity / community state ===
    /// Current member's pseudonym key for the given community.
    /// Empty string if absent (matches the pre-port `unwrap_or_default`).
    fn my_pseudonym_key(&self, community_id: &str) -> String;

    /// Locked identity secret bytes, or `None` if vault is locked.
    fn identity_secret(&self) -> Option<[u8; 32]>;

    /// The scope fan-out sends run in; it ends with the session that
    /// owns the identity (plan C4).
    fn scope(&self) -> std::sync::Arc<rekindle_lifecycle::SessionScope>;

    /// The host's generator (plan C9.2): every send's fresh message id
    /// (`SignedEnvelope::message_id`), so a seeded host fixes the trace.
    fn rng(&self) -> std::sync::Arc<dyn rekindle_utils::RandomSource>;

    // === Dedup (interior mutability) ===
    fn check_and_insert_dedup(&self, community_id: &str, sender: &str, dedup_key: &str);

    // === Peer overlay reads ===
    /// Snapshot of the current gossip peers for the community, or
    /// `None` if the community / gossip overlay is missing.
    fn current_peers(&self, community_id: &str) -> Option<Vec<PeerInfo>>;

    /// Pseudonym → reliability score in `[0.0, 1.0]`. Peers absent
    /// from the map are treated as neutral (0.5) by `peer_select`.
    fn peer_reliability_scores(&self, community_id: &str) -> HashMap<String, f64>;

    /// Last-known status string ("online" / "away" / etc.) for a peer
    /// in the community, or `None` if unknown.
    fn online_member_status(&self, community_id: &str, peer_key: &str) -> Option<String>;

    // === Peer overlay mutations ===
    /// Push a signed envelope onto the per-community pending-mesh
    /// queue when fan-out finds zero peers.
    fn enqueue_pending_mesh(&self, community_id: &str, signed: SignedEnvelope);

    /// Patch a peer's route_blob after re-resolving from DHT. The
    /// implementation also updates the `online_members` mirror so the
    /// next presence-poll cycle preserves the fresh route.
    fn update_peer_route(
        &self,
        community_id: &str,
        peer_key: &str,
        status: &str,
        route_blob: Vec<u8>,
    );

    /// Bump a peer's reliability counters and mark dirty for the
    /// next periodic SQLite flush.
    fn record_peer_reliability(&self, community_id: &str, peer_key: &str, success: bool);

    // === Route resolution (async) ===
    /// Look up a usable route different from the failed send's blob.
    async fn resolve_peer_route_from_dht(
        &self,
        community_id: &str,
        peer_pseudonym: &str,
        failed_blob: &[u8],
    ) -> Option<Vec<u8>>;

    /// Single-flight gate coalescing concurrent `(community, peer)`
    /// route re-resolutions — one task leads the DHT lookup, the rest
    /// wait and retry against the written-back route. Implementations
    /// hold one `ResolveGate` per node for its lifetime.
    fn resolve_gate(&self) -> &crate::resolve_gate::ResolveGate;

    // === Transport (async) ===
    /// Import the remote private route and send the payload via
    /// `app_message`. A rejected datagram cannot be repaired by a route refresh.
    async fn send_app_message(
        &self,
        route_blob: &[u8],
        data: Vec<u8>,
    ) -> Result<(), GossipSendError>;
}
