//! Peer tracking, route caching, and circuit breaking.
//!
//! Manages known peers, their cached route blobs with staleness-aware
//! eviction, and per-peer circuit breakers that prevent flooding dead
//! routes with repeated timeout failures.

use std::collections::HashMap;
use tokio::time::Instant;

use tokio::sync::broadcast;

/// How many route changes a slow subscriber may fall behind by.
const UPDATES_CAPACITY: usize = 64;

/// Cached route blob with import timestamp for staleness detection.
#[derive(Debug, Clone)]
struct CachedRoute {
    blob: Vec<u8>,
    imported_at: Instant,
    /// Whether an import of this blob was traced since it was cached or
    /// since Veilid last evicted its import ([`PeerRegistry::first_import`]).
    import_traced: bool,
    /// Veilid evicted this blob's import after a failed remote test, and
    /// the peer's profile has not been read since: the blob is no cache
    /// hit until a read names it again ([`PeerRegistry::peers_with_blobs`]).
    revalidate: bool,
    /// A group ring re-read the profile for this eviction
    /// ([`PeerRegistry::claim_eviction_read`]).
    ring_read: bool,
    /// A send's read named this evicted blob again and probed it
    /// ([`PeerRegistry::claim_eviction_probe`]): one probe per eviction.
    probe_claimed: bool,
    /// A read of the peer's profile named this evicted blob again: no
    /// proof it delivers, but a receipt, a one-shot send or a call may go
    /// on it as before ([`PeerRegistry::get_route`]); an outbox row waits
    /// for an answer over it ([`PeerRegistry::answered_route`]).
    named: bool,
}

/// Per-peer failure tracking for circuit breaking.
#[derive(Debug)]
struct CircuitState {
    failure_count: u32,
    last_failure: Instant,
}

/// Registry of known peers with route caching and circuit breaking.
pub struct PeerRegistry {
    /// Route blob cache: peer_key → cached route.
    routes: HashMap<String, CachedRoute>,
    /// Circuit breaker state: peer_key → failure tracking.
    circuits: HashMap<String, CircuitState>,
    /// TTL for cached routes in seconds.
    route_ttl_secs: u64,
    /// Consecutive failures before the circuit trips.
    circuit_threshold: u32,
    /// Cooldown period in seconds after the circuit trips.
    circuit_cooldown_secs: u64,
    /// The peer whose cached route changed, for whoever follows routes
    /// (a live call's roster heal).
    updates: broadcast::Sender<String>,
    /// Per peer, how many times its cached route changed (a new blob, an
    /// invalidation, a stale eviction): a probe answering late is honoured
    /// only while nothing changed since it began
    /// ([`Self::route_generation`]). Kept past a route's removal, so a
    /// removal and a recache of the same blob still count as changes.
    generations: HashMap<String, u64>,
}

impl PeerRegistry {
    pub fn new(route_ttl_secs: u64, circuit_threshold: u32, circuit_cooldown_secs: u64) -> Self {
        Self {
            routes: HashMap::new(),
            circuits: HashMap::new(),
            route_ttl_secs,
            circuit_threshold,
            circuit_cooldown_secs,
            updates: broadcast::channel(UPDATES_CAPACITY).0,
            generations: HashMap::new(),
        }
    }

    /// `peer_key`'s route generation: it moves on every change of the
    /// cached route, never on a recache of the same blob.
    #[must_use]
    pub fn route_generation(&self, peer_key: &str) -> u64 {
        self.generations.get(peer_key).copied().unwrap_or_default()
    }

    fn route_changed(&mut self, peer_key: &str) {
        *self.generations.entry(peer_key.to_string()).or_default() += 1;
    }

    /// Cache a peer's route blob; a new blob is announced on
    /// [`updates`](Self::updates).
    pub fn cache_route(&mut self, peer_key: &str, blob: Vec<u8>) {
        if blob.is_empty() {
            return;
        }
        let held = self
            .routes
            .get(peer_key)
            .filter(|cached| cached.blob == blob);
        // An evicted blob named again is no proof its route delivers
        // (#134 pair run 3b: a re-read re-admitted it and the frames sent
        // on it were lost): only an answer over it re-admits it
        // ([`Self::readmit`]).
        if held.is_some_and(|cached| cached.revalidate) {
            if let Some(cached) = self.routes.get_mut(peer_key) {
                cached.named = true;
            }
            return;
        }
        let changed = held.is_none();
        let import_traced = held.is_some_and(|cached| cached.import_traced);
        self.routes.insert(
            peer_key.to_string(),
            CachedRoute {
                blob,
                imported_at: Instant::now(),
                import_traced,
                revalidate: false,
                ring_read: false,
                probe_claimed: false,
                named: false,
            },
        );
        if changed {
            self.route_changed(peer_key);
            // No subscriber is fine: nobody follows routes right now.
            let _ = self.updates.send(peer_key.to_string());
        }
    }

    /// The peers whose cached route changes from now on.
    pub fn updates(&self) -> broadcast::Receiver<String> {
        self.updates.subscribe()
    }

    /// Get a cached route blob if it's not stale: an evicted one only once
    /// a read has named it again (a receipt, a one-shot send or a call may
    /// go on it; an outbox row takes [`Self::answered_route`]).
    pub fn get_route(&self, peer_key: &str) -> Option<&[u8]> {
        let cached = self.routes.get(peer_key)?;
        if (cached.revalidate && !cached.named) || self.expired(cached) {
            return None;
        }
        Some(&cached.blob)
    }

    /// [`Self::get_route`], but never an evicted blob before an answer over
    /// it re-admits it ([`Self::readmit`]): what an outbox row or a ring
    /// may go on (defect 171).
    pub fn answered_route(&self, peer_key: &str) -> Option<&[u8]> {
        let cached = self.routes.get(peer_key)?;
        if cached.revalidate || self.expired(cached) {
            return None;
        }
        Some(&cached.blob)
    }

    /// An eviction's probe went unanswered: the next probe of the blob,
    /// a suspect round's at its pace, may claim it again.
    pub fn release_eviction_probe(&mut self, peer_key: &str) {
        if let Some(cached) = self.routes.get_mut(peer_key) {
            cached.probe_claimed = false;
        }
    }

    /// The evicted blob a read has named again, while its TTL runs: a
    /// ring's retry probes it again without another read.
    pub fn named_evicted(&self, peer_key: &str) -> Option<Vec<u8>> {
        let cached = self.routes.get(peer_key)?;
        (cached.revalidate && cached.named && !self.expired(cached)).then(|| cached.blob.clone())
    }

    /// A peer's cached blob while its TTL runs, awaiting a read of their
    /// profile or not: what a suspect round compares its read against and
    /// probes ([`Self::get_route`] is the send's cache hit).
    pub fn held_route(&self, peer_key: &str) -> Option<&[u8]> {
        let cached = self.routes.get(peer_key)?;
        (!self.expired(cached)).then_some(cached.blob.as_slice())
    }

    fn expired(&self, cached: &CachedRoute) -> bool {
        cached.imported_at.elapsed().as_secs() > self.route_ttl_secs
    }

    /// Remove a peer's cached route if its TTL ran out. A route awaiting
    /// revalidation stays: it is the blob a read of the peer's profile
    /// compares against, and a recache of it is no change.
    pub fn drop_stale_route(&mut self, peer_key: &str) {
        if self
            .routes
            .get(peer_key)
            .is_some_and(|cached| self.expired(cached))
        {
            self.routes.remove(peer_key);
            self.route_changed(peer_key);
        }
    }

    /// Remove a peer's cached route.
    pub fn invalidate_route(&mut self, peer_key: &str) {
        if self.routes.remove(peer_key).is_some() {
            self.route_changed(peer_key);
        }
    }

    /// Remove a peer's cached route only while it is still `blob`, the one
    /// that failed: a route cached since (a refresh, their profile watch)
    /// is not the one in question and stays (live finding CR2).
    pub fn invalidate_route_blob(&mut self, peer_key: &str, blob: &[u8]) {
        if self
            .routes
            .get(peer_key)
            .is_some_and(|cached| cached.blob == blob)
        {
            self.routes.remove(peer_key);
            self.route_changed(peer_key);
        }
    }

    /// Peers holding a blob whose import Veilid evicted. The blob is no
    /// cache hit until the peer's profile is read again: a send resolves
    /// it, and the read caches the publication it finds, this blob again
    /// (the route may be alive; Veilid's import is idempotent) or a newer
    /// one. Re-imported from memory, a superseded blob was sent into round
    /// after round once no watch of the profile was open (defect 154). The
    /// next import is traced again ([`Self::first_import`]).
    pub fn peers_with_blobs(&mut self, blobs: &[Vec<u8>]) -> Vec<String> {
        self.routes
            .iter_mut()
            .filter(|(_, cached)| blobs.contains(&cached.blob))
            .map(|(key, cached)| {
                cached.import_traced = false;
                cached.revalidate = true;
                cached.ring_read = false;
                cached.probe_claimed = false;
                cached.named = false;
                key.clone()
            })
            .collect()
    }

    /// Whether a group ring may read `peer_key`'s profile for the eviction
    /// of the blob it holds, taking that read: one per eviction. With the
    /// import evicted, a read is the only way the ring can send at all, so
    /// it is not charged to the per-peer re-read budget that bounds reads
    /// of a route still held.
    pub fn claim_eviction_read(&mut self, peer_key: &str) -> bool {
        let ttl = self.route_ttl_secs;
        let Some(cached) = self.routes.get_mut(peer_key) else {
            return false;
        };
        let claimed =
            cached.revalidate && !cached.ring_read && cached.imported_at.elapsed().as_secs() <= ttl;
        if claimed {
            cached.ring_read = true;
        }
        claimed
    }

    /// Whether `blob` is `peer_key`'s held route and Veilid evicted its
    /// import: suspect until an answer over it re-admits it.
    #[must_use]
    pub fn evicted(&self, peer_key: &str, blob: &[u8]) -> bool {
        self.routes
            .get(peer_key)
            .is_some_and(|cached| cached.revalidate && cached.blob == blob && !self.expired(cached))
    }

    /// Whether a send may probe `peer_key`'s evicted blob, taking that
    /// probe: one per eviction. A probe that goes unanswered leaves the
    /// blob failure-cached, and the suspect rounds re-probe it at their
    /// own pace.
    pub fn claim_eviction_probe(&mut self, peer_key: &str) -> bool {
        let ttl = self.route_ttl_secs;
        let Some(cached) = self.routes.get_mut(peer_key) else {
            return false;
        };
        let claimed = cached.revalidate
            && !cached.probe_claimed
            && cached.imported_at.elapsed().as_secs() <= ttl;
        if claimed {
            cached.probe_claimed = true;
        }
        claimed
    }

    /// An answer over `blob` (a probe's, a ring call's) proved its route
    /// delivers: it is `peer_key`'s cached route again, an evicted import
    /// re-admitted, and the change is published so the rows waiting for a
    /// route go now.
    pub fn readmit(&mut self, peer_key: &str, blob: Vec<u8>) {
        let evicted = self
            .routes
            .get(peer_key)
            .is_some_and(|cached| cached.revalidate && cached.blob == blob);
        if !evicted {
            self.cache_route(peer_key, blob);
            return;
        }
        if let Some(cached) = self.routes.get_mut(peer_key) {
            cached.revalidate = false;
            cached.ring_read = false;
            cached.probe_claimed = false;
            cached.named = false;
            cached.imported_at = Instant::now();
        }
        self.route_changed(peer_key);
        let _ = self.updates.send(peer_key.to_string());
    }

    /// Whether an import of `peer_key`'s route `blob` is the first since
    /// the blob was cached or its import was evicted: a send importing the
    /// cached route each time is traced once, not per lookup. A blob not
    /// cached for the peer is always a first import.
    pub fn first_import(&mut self, peer_key: &str, blob: &[u8]) -> bool {
        match self.routes.get_mut(peer_key) {
            Some(cached) if cached.blob == blob => {
                !std::mem::replace(&mut cached.import_traced, true)
            }
            _ => true,
        }
    }

    /// Evict all stale routes and return the keys of evicted peers.
    pub fn evict_stale_routes(&mut self) -> Vec<String> {
        let now = Instant::now();
        let stale_keys: Vec<String> = self
            .routes
            .iter()
            .filter(|(_, cached)| {
                now.duration_since(cached.imported_at).as_secs() > self.route_ttl_secs
            })
            .map(|(key, _)| key.clone())
            .collect();

        for key in &stale_keys {
            self.routes.remove(key);
            self.route_changed(key);
        }
        stale_keys
    }

    // ── Circuit breaker ──────────────────────────────────────────────

    /// Check if the circuit breaker is open (tripped) for a peer.
    pub fn is_circuit_open(&self, peer_key: &str) -> bool {
        match self.circuits.get(peer_key) {
            Some(state) => {
                state.failure_count >= self.circuit_threshold
                    && state.last_failure.elapsed().as_secs() < self.circuit_cooldown_secs
            }
            None => false,
        }
    }

    /// Maximum number of circuit breaker entries to prevent memory exhaustion
    /// from an attacker sending from many pseudonyms.
    const MAX_CIRCUIT_ENTRIES: usize = 4096;

    /// Record a failure against a peer's circuit breaker.
    ///
    /// If the circuits map exceeds `MAX_CIRCUIT_ENTRIES`, the oldest entry
    /// (by `last_failure` timestamp) is evicted before inserting. This bounds
    /// memory growth from attackers using many pseudonyms.
    pub fn record_failure(&mut self, peer_key: &str) {
        // Evict oldest if at capacity and this is a new key
        if self.circuits.len() >= Self::MAX_CIRCUIT_ENTRIES && !self.circuits.contains_key(peer_key)
        {
            if let Some(oldest_key) = self
                .circuits
                .iter()
                .min_by_key(|(_, state)| state.last_failure)
                .map(|(k, _)| k.clone())
            {
                self.circuits.remove(&oldest_key);
            }
        }

        let entry = self
            .circuits
            .entry(peer_key.to_string())
            .or_insert(CircuitState {
                failure_count: 0,
                last_failure: Instant::now(),
            });
        entry.failure_count += 1;
        entry.last_failure = Instant::now();
    }

    /// Reset the circuit breaker for a peer on successful communication.
    pub fn reset_circuit(&mut self, peer_key: &str) {
        self.circuits.remove(peer_key);
    }

    // ── Introspection (for CLI/TUI display) ─────────────────────────

    /// Number of known peers with valid (non-stale) cached routes.
    pub fn route_count(&self) -> usize {
        self.routes
            .iter()
            .filter(|(_, cached)| cached.imported_at.elapsed().as_secs() <= self.route_ttl_secs)
            .count()
    }

    /// Total number of cached routes, including stale ones.
    pub fn total_cached(&self) -> usize {
        self.routes.len()
    }

    /// Number of peers with tripped circuit breakers.
    pub fn circuit_open_count(&self) -> usize {
        self.circuits
            .keys()
            .filter(|key| self.is_circuit_open(key))
            .count()
    }

    /// Summary of peer health states for dashboard display.
    pub fn circuit_summary(&self) -> CircuitSummary {
        let total = self.routes.len();
        let healthy = self.route_count();
        let circuit_open = self.circuit_open_count();
        let degraded = total.saturating_sub(healthy).saturating_sub(circuit_open);
        CircuitSummary {
            total,
            healthy,
            degraded,
            circuit_open,
        }
    }

    /// Point-in-time snapshot of all known peers for display.
    ///
    /// Returns display-ready data — no locks needed by the caller.
    /// Sorted by key for stable display ordering.
    pub fn snapshot(&self) -> Vec<PeerSnapshot> {
        let mut peers: Vec<PeerSnapshot> = self
            .routes
            .iter()
            .map(|(key, cached)| {
                let age_secs = cached.imported_at.elapsed().as_secs();
                let is_stale = age_secs > self.route_ttl_secs;
                let circuit = self.circuits.get(key);
                let circuit_open = self.is_circuit_open(key);
                let failure_count = circuit.map_or(0, |c| c.failure_count);

                let key_short = rekindle_utils::text::abbreviate(key, 8, 4);

                PeerSnapshot {
                    key: key.clone(),
                    key_short,
                    has_route: !is_stale,
                    route_age_secs: age_secs,
                    circuit_open,
                    failure_count,
                }
            })
            .collect();

        peers.sort_by(|a, b| a.key.cmp(&b.key));
        peers
    }
}

/// Strand Relay sender state beside the route cache (plan E2.1): the
/// status-probe cooldown per target (§13.5). The relay routes' circuit
/// breakers (Wave 7 P7.3, `rekindle_route::relay`) join it at E5.5 with
/// the relay send.
#[derive(Default)]
pub struct RelayState {
    probe_cooldown: parking_lot::Mutex<HashMap<String, u64>>,
    /// The probes awaiting an answer: `(friend asked, target)` and when
    /// (plan audit G8).
    pending_probes: parking_lot::Mutex<HashMap<(String, String), u64>>,
}

impl RelayState {
    /// Whether a probe for `target` may go now (none in the last
    /// `cooldown_secs`); taking the slot when it may. Entries older than
    /// four cooldowns are dropped so the map stays small.
    pub fn take_probe_slot(&self, target: &str, now_secs: u64, cooldown_secs: u64) -> bool {
        let mut cooldown = self.probe_cooldown.lock();
        if let Some(&last) = cooldown.get(target) {
            if now_secs.saturating_sub(last) < cooldown_secs {
                return false;
            }
        }
        cooldown.insert(target.to_string(), now_secs);
        let horizon = cooldown_secs.saturating_mul(4);
        cooldown.retain(|_, &mut t| now_secs.saturating_sub(t) <= horizon);
        true
    }

    /// Remember that `friend` was asked about `target` at `now_secs`.
    /// Probes older than `ttl_secs` are dropped so the map stays small.
    pub fn record_probe(&self, friend: &str, target: &str, now_secs: u64, ttl_secs: u64) {
        let mut pending = self.pending_probes.lock();
        pending.retain(|_, &mut t| now_secs.saturating_sub(t) <= ttl_secs);
        pending.insert((friend.to_string(), target.to_string()), now_secs);
    }

    /// Whether `friend` answering about `target` at `now_secs` answers a
    /// probe of ours sent within `ttl_secs`; the probe is used up, so one
    /// probe takes one answer.
    pub fn take_probe_answer(
        &self,
        friend: &str,
        target: &str,
        now_secs: u64,
        ttl_secs: u64,
    ) -> bool {
        self.pending_probes
            .lock()
            .remove(&(friend.to_string(), target.to_string()))
            .is_some_and(|asked| now_secs.saturating_sub(asked) <= ttl_secs)
    }

    /// Forget the probe cooldowns and pending probes (lock): the next
    /// identity's probes are its own.
    pub fn clear_probes(&self) {
        self.probe_cooldown.lock().clear();
        self.pending_probes.lock().clear();
    }
}

/// Re-exported from `rekindle_types::display` — the SSOT definitions.
pub use rekindle_types::display::{CircuitSummary, PeerSnapshot};

/// Public re-export for external use in circuit breaker checks.
pub type CircuitBreaker = PeerRegistry;

#[cfg(test)]
#[path = "peer_registry_tests.rs"]
mod tests;
