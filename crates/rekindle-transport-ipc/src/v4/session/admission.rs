//! Peer admission: the listener's decision on a dialler.
//!
//! The listener decides after Noise msg1, from the dialler's static key as
//! Noise authenticated it and from both peers' kernel credentials, and
//! before it writes msg2: a refused dialler receives no handshake response,
//! only the closed connection, and learns nothing about the listener's
//! policy.
//!
//! A peer's identity on the transport is its peer id, the BLAKE3 hash of
//! that authenticated static key ([`peer_id_of`]). The dialler's
//! `CHANNEL_HELLO` repeats it; a HELLO naming another peer id is refused
//! (`HandshakeError::PeerKeyMismatch`).
//!
//! An admission grants a clearance ceiling and, optionally, a principal: the
//! name the policy knows the peer by. The session's clearance is the lowest
//! of the listener's configured clearance, the dialler's proposal and that
//! ceiling. The principal is carried to the application on every
//! `ConnectionInfo` and `ConnectionHandle`.
//!
//! Policies provided:
//!
//! - [`SameUid`]: any key from a process of the listener's own user, up to
//!   one ceiling, with no principal.
//! - [`Registry`]: registered peers by name, each with its clearance, its
//!   current key and, during a key rotation, a pending key, both admitted;
//!   an optional expiry checked against the time of admission; a generation
//!   counted across rotations and revocations; and a policy for keys no
//!   registration holds. Every peer must run as the listener's user.
//! - [`Quota`]: another policy's admissions, at most a number of sessions
//!   at once per peer (its principal, or its peer id when it has none).
//! - [`Classed`]: another policy's admissions, each given the class of
//!   traffic its principal is registered to carry.
//! - [`AdmissionChain`]: policies in order; the first refusal ends it.
//!
//! An admission may also name the class of traffic the peer's session
//! carries (`bulk::Class`): its turn for the process's bulk buffers and
//! workers when sessions wait for them. A session whose admission names
//! none carries the listener's `HandshakeConfig::class`.
//!
//! Every decision, admission or refusal at any stage, is passed to the
//! server's [`AdmissionAudit`] as an [`AdmissionEvent`], when one is
//! configured (`ServerConfig::with_audit`).
//!
//! A session an admission counts holds a [`Slot`] of a [`Tally`] for its
//! life: the slot is released when the session's handshake fails or the
//! session ends. The server keeps a per-user tally of its own, checked when
//! a connection is accepted, before any handshake work
//! (`SessionConfig::max_connections_per_uid`).

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::SystemTime;

use parking_lot::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::v4::bulk::Class;
use crate::v4::socket::PeerCredentials;
use crate::v4::wire::clearance::Clearance;

/// The peer id of a static public key: its BLAKE3 hash.
#[must_use]
pub fn peer_id_of(static_public_key: &[u8]) -> [u8; 32] {
    *blake3::hash(static_public_key).as_bytes()
}

/// The credentials of both ends of a connection: the listener's own and
/// the dialler's, as the kernel latched them at connect
/// (`socket::PeerCredentials`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerPair {
    pub local: PeerCredentials,
    pub remote: PeerCredentials,
}

impl PeerPair {
    /// Whether the dialler runs as the listener's user.
    #[must_use]
    pub fn same_uid(&self) -> bool {
        self.local.uid == self.remote.uid
    }
}

/// What a listener decides a dialler's admission on.
#[derive(Debug, Clone, Copy)]
pub struct AdmissionRequest<'a> {
    /// The dialler's static public key, authenticated by Noise msg1.
    pub remote_static: &'a [u8; 32],
    /// The dialler's peer id ([`peer_id_of`] its static key).
    pub peer_id: [u8; 32],
    /// Both ends' kernel credentials.
    pub peers: PeerPair,
    /// The time of the decision, against which expiries are checked.
    pub now: SystemTime,
}

/// A dialler's admission.
#[derive(Debug)]
pub struct Admitted {
    /// The most clearance the session may agree for this peer.
    pub clearance: Clearance,
    /// The name the policy knows the peer by, if any.
    pub principal: Option<Arc<str>>,
    /// The class of traffic the peer's session carries, if the policy
    /// says.
    pub class: Option<Class>,
    /// The quota slots this session holds for its life.
    pub holds: Holds,
}

impl Admitted {
    /// An admission at `clearance` under `principal`, naming no class and
    /// holding no slot.
    #[must_use]
    pub fn new(clearance: Clearance, principal: Option<Arc<str>>) -> Self {
        Self { clearance, principal, class: None, holds: Holds::default() }
    }

    /// This admission, its session carrying `class`.
    #[must_use]
    pub fn with_class(mut self, class: Class) -> Self {
        self.class = Some(class);
        self
    }
}

/// Admissions are equal when they grant the same clearance and class under
/// the same principal; the slots they hold are not compared.
impl PartialEq for Admitted {
    fn eq(&self, other: &Self) -> bool {
        self.clearance == other.clearance && self.principal == other.principal && self.class == other.class
    }
}

impl Eq for Admitted {}

/// Why a dialler was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// No registration holds the dialler's key, and the policy admits no
    /// unregistered key.
    Unregistered,
    /// The dialler does not run as a user the policy admits.
    UidDisallowed,
    /// The registration holding the dialler's key expired before the time
    /// of admission.
    Expired,
    /// The dialler already holds as many sessions as its quota allows.
    QuotaExhausted,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unregistered => f.write_str("peer key is not registered"),
            Self::UidDisallowed => f.write_str("peer user is not admitted"),
            Self::Expired => f.write_str("peer key registration expired"),
            Self::QuotaExhausted => f.write_str("peer session quota exhausted"),
        }
    }
}

impl std::error::Error for Refusal {}

/// A listener's admission policy. Called once per handshake, on the
/// accepting task, between Noise msg1 and msg2: it must not block.
pub trait PeerAdmission: Send + Sync + 'static {
    /// Admit the dialler `request` describes, or refuse it.
    ///
    /// # Errors
    ///
    /// The [`Refusal`] that ends the handshake without a response.
    fn admit(&self, request: &AdmissionRequest<'_>) -> Result<Admitted, Refusal>;
}

impl<P: PeerAdmission + ?Sized> PeerAdmission for Arc<P> {
    fn admit(&self, request: &AdmissionRequest<'_>) -> Result<Admitted, Refusal> {
        (**self).admit(request)
    }
}

// ── Audit ──────────────────────────────────────────────────────────

/// What a listener decided on one connection.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Decision {
    /// Admitted under `principal` at `clearance`, carrying `class`: the
    /// session runs.
    Admitted { principal: Option<Arc<str>>, clearance: Clearance, class: Class },
    /// Refused at accept: the dialler's user holds `max` connections
    /// (`SessionConfig::max_connections_per_uid`). No handshake ran.
    UserLimit { max: u32 },
    /// An admitted session ended because a newer session of the same peer
    /// superseded it (`AtQuota::Supersede`).
    Superseded,
    /// An admitted session has ended, however it ended, and everything
    /// it held is released: its connection permit, its user's slot, its
    /// quota slots. Recorded after the release, so a dialler that was
    /// refused for want of any of them is admitted from this record on.
    Ended,
    /// Refused by the admission policy after Noise msg1, before msg2.
    Refused(Refusal),
    /// The connection failed before its session ran: credentials refused,
    /// a handshake failure before a key was authenticated or after
    /// admission, server shutdown, or the socket's conversion.
    Failed { code: crate::v4::wire::failure::FailureCode, detail: String },
}

/// One admission decision, as the listener records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmissionEvent {
    /// The server's connection number.
    pub conn_id: u64,
    /// The time of the decision.
    pub at: SystemTime,
    /// The dialler's kernel credentials, latched at connect; `None` when
    /// the kernel did not report them.
    pub peer_credentials: Option<PeerCredentials>,
    /// The dialler's peer id, once Noise msg1 authenticated its key.
    pub peer_id: Option<[u8; 32]>,
    pub decision: Decision,
}

/// Where a server records every admission decision: each admission and
/// each refusal, whatever its stage. Called on the connection's task: it
/// must not block.
pub trait AdmissionAudit: Send + Sync + 'static {
    fn record(&self, event: &AdmissionEvent);
}

impl<T: AdmissionAudit + ?Sized> AdmissionAudit for Arc<T> {
    fn record(&self, event: &AdmissionEvent) {
        (**self).record(event);
    }
}

/// A policy observed: what it was asked about and what it refused, so the
/// caller can record a decision the handshake's error does not carry.
pub struct Observed {
    policy: Arc<dyn PeerAdmission>,
    seen: Mutex<Option<([u8; 32], Option<Refusal>)>>,
}

impl Observed {
    #[must_use]
    pub fn new(policy: Arc<dyn PeerAdmission>) -> Self {
        Self { policy, seen: Mutex::new(None) }
    }

    /// The peer id the policy was asked about, if it was asked.
    #[must_use]
    pub fn peer_id(&self) -> Option<[u8; 32]> {
        self.seen.lock().map(|(peer_id, _)| peer_id)
    }

    /// The policy's refusal, if it refused.
    #[must_use]
    pub fn refusal(&self) -> Option<Refusal> {
        self.seen.lock().and_then(|(_, refusal)| refusal)
    }
}

impl std::fmt::Debug for Observed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Observed").field("seen", &*self.seen.lock()).finish_non_exhaustive()
    }
}

impl PeerAdmission for Observed {
    fn admit(&self, request: &AdmissionRequest<'_>) -> Result<Admitted, Refusal> {
        let result = self.policy.admit(request);
        *self.seen.lock() = Some((request.peer_id, result.as_ref().err().copied()));
        result
    }
}

// ── Slots ──────────────────────────────────────────────────────────

/// What a [`Tally`] counts sessions of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SlotKey {
    /// A user, by the uid its kernel credentials carry.
    Uid(u32),
    /// A peer by the principal an admission named it.
    Principal(Arc<str>),
    /// A peer with no principal, by its peer id.
    Peer([u8; 32]),
}

/// One holder of a slot, in admission order.
#[derive(Debug)]
struct Holder {
    id: u64,
    superseded: CancellationToken,
}

#[derive(Debug, Default)]
struct Holders {
    next_id: u64,
    by_key: HashMap<SlotKey, VecDeque<Holder>>,
}

/// The sessions held per key, oldest first. Shared by the [`Slot`]s it
/// issues.
#[derive(Debug, Default)]
pub struct Tally {
    holders: Mutex<Holders>,
}

impl Tally {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// A slot for `key`, or `None` when `key` already holds `max`.
    #[must_use]
    pub fn try_hold(self: &Arc<Self>, key: SlotKey, max: u32) -> Option<Slot> {
        let mut holders = self.holders.lock();
        let held = holders.by_key.get(&key).map_or(0, VecDeque::len);
        if held >= max as usize {
            return None;
        }
        Some(self.hold_locked(&mut holders, key))
    }

    /// A slot for `key`, superseding as many of its oldest holders as
    /// keep it within `max`: each superseded slot's
    /// [`Slot::superseded`] completes and it no longer counts. `None` only
    /// when `max` is 0.
    #[must_use]
    pub fn hold_superseding(self: &Arc<Self>, key: SlotKey, max: u32) -> Option<Slot> {
        if max == 0 {
            return None;
        }
        let mut holders = self.holders.lock();
        if let Some(queue) = holders.by_key.get_mut(&key) {
            while queue.len() >= max as usize {
                if let Some(oldest) = queue.pop_front() {
                    oldest.superseded.cancel();
                }
            }
        }
        Some(self.hold_locked(&mut holders, key))
    }

    fn hold_locked(self: &Arc<Self>, holders: &mut Holders, key: SlotKey) -> Slot {
        let id = holders.next_id;
        holders.next_id = holders.next_id.wrapping_add(1);
        let superseded = CancellationToken::new();
        holders.by_key.entry(key.clone()).or_default().push_back(Holder {
            id,
            superseded: superseded.clone(),
        });
        Slot { tally: Arc::clone(self), key, id, superseded }
    }

    /// The sessions `key` holds now.
    #[must_use]
    pub fn held(&self, key: &SlotKey) -> u32 {
        let holders = self.holders.lock();
        let held = holders.by_key.get(key).map_or(0, VecDeque::len);
        u32::try_from(held).unwrap_or(u32::MAX)
    }
}

/// One session counted by a [`Tally`] until this is dropped or a newer
/// holder supersedes it.
#[derive(Debug)]
pub struct Slot {
    tally: Arc<Tally>,
    key: SlotKey,
    id: u64,
    superseded: CancellationToken,
}

impl Slot {
    /// What this slot is counted under.
    #[must_use]
    pub fn key(&self) -> &SlotKey {
        &self.key
    }

    /// Whether a newer holder superseded this slot.
    #[must_use]
    pub fn is_superseded(&self) -> bool {
        self.superseded.is_cancelled()
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut holders = self.tally.holders.lock();
        if let Some(queue) = holders.by_key.get_mut(&self.key) {
            queue.retain(|holder| holder.id != self.id);
            if queue.is_empty() {
                holders.by_key.remove(&self.key);
            }
        }
    }
}

/// The slots one session holds.
#[derive(Debug, Default)]
pub struct Holds(Vec<Slot>);

impl Holds {
    /// Hold `slot` with the others.
    pub fn push(&mut self, slot: Slot) {
        self.0.push(slot);
    }

    /// Hold every slot of `other` with these.
    pub fn absorb(&mut self, other: Holds) {
        self.0.extend(other.0);
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The keys the held slots are counted under.
    pub fn keys(&self) -> impl Iterator<Item = &SlotKey> {
        self.0.iter().map(Slot::key)
    }

    /// Completes when a newer holder supersedes any of these slots; never
    /// when there are none.
    pub async fn superseded(&self) {
        if self.0.is_empty() {
            return std::future::pending().await;
        }
        let mut waits: Vec<_> = self.0.iter().map(|slot| Box::pin(slot.superseded.cancelled())).collect();
        std::future::poll_fn(|context| {
            if waits.iter_mut().any(|wait| std::future::Future::poll(wait.as_mut(), context).is_ready()) {
                std::task::Poll::Ready(())
            } else {
                std::task::Poll::Pending
            }
        })
        .await;
    }
}

/// What a [`Quota`] does with a dialler already holding `max_sessions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtQuota {
    /// Refuse the dialler (`Refusal::QuotaExhausted`) before the listener
    /// answers.
    Refuse,
    /// Admit the dialler and end the peer's oldest session: a restarted
    /// peer replaces its predecessor even before the predecessor's loss is
    /// detected.
    Supersede,
}

/// Another policy's admissions, at most `max_sessions` at once per peer:
/// per principal when the policy names one, per peer id otherwise. At the
/// quota a dialler is refused or supersedes the peer's oldest session
/// ([`AtQuota`]); an admitted session holds its slot until it ends. A
/// principal may be given a number of its own ([`Self::holding`]).
pub struct Quota {
    policy: Arc<dyn PeerAdmission>,
    max_sessions: u32,
    by_principal: HashMap<Arc<str>, u32>,
    when_full: AtQuota,
    tally: Arc<Tally>,
}

impl Quota {
    /// A quota refusing diallers at `max_sessions`.
    #[must_use]
    pub fn new(policy: Arc<dyn PeerAdmission>, max_sessions: u32) -> Self {
        Self { policy, max_sessions, by_principal: HashMap::new(), when_full: AtQuota::Refuse, tally: Tally::new() }
    }

    /// A quota whose newest session supersedes the oldest at
    /// `max_sessions`.
    #[must_use]
    pub fn superseding(policy: Arc<dyn PeerAdmission>, max_sessions: u32) -> Self {
        Self { policy, max_sessions, by_principal: HashMap::new(), when_full: AtQuota::Supersede, tally: Tally::new() }
    }

    /// This quota, `principal` holding at most `max_sessions` at once in
    /// place of the number every other peer is held to: for a principal
    /// that is one program run many times at once, beside principals that
    /// are each one process.
    #[must_use]
    pub fn holding(mut self, principal: &str, max_sessions: u32) -> Self {
        self.by_principal.insert(Arc::from(principal), max_sessions);
        self
    }

    /// The sessions `key` holds under this quota now.
    #[must_use]
    pub fn held(&self, key: &SlotKey) -> u32 {
        self.tally.held(key)
    }
}

impl std::fmt::Debug for Quota {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Quota")
            .field("max_sessions", &self.max_sessions)
            .field("by_principal", &self.by_principal)
            .field("when_full", &self.when_full)
            .field("tally", &self.tally)
            .finish_non_exhaustive()
    }
}

impl PeerAdmission for Quota {
    fn admit(&self, request: &AdmissionRequest<'_>) -> Result<Admitted, Refusal> {
        let mut admitted = self.policy.admit(request)?;
        let (key, max_sessions) = match &admitted.principal {
            Some(principal) => (
                SlotKey::Principal(Arc::clone(principal)),
                self.by_principal.get(principal).copied().unwrap_or(self.max_sessions),
            ),
            None => (SlotKey::Peer(request.peer_id), self.max_sessions),
        };
        let slot = match self.when_full {
            AtQuota::Refuse => self.tally.try_hold(key, max_sessions),
            AtQuota::Supersede => self.tally.hold_superseding(key, max_sessions),
        }
        .ok_or(Refusal::QuotaExhausted)?;
        admitted.holds.push(slot);
        Ok(admitted)
    }
}

// ── Policies ───────────────────────────────────────────────────────

/// Policies applied in order, every one deciding on the same request: the
/// first refusal refuses the dialler and the policies after it are not
/// asked, and the slots the earlier ones took are released; an admission by
/// all grants the lowest of their clearances, the first principal and the
/// first class any of them names, holding every slot they took. An empty
/// chain admits nothing
/// (`Refusal::Unregistered`).
#[derive(Default)]
pub struct AdmissionChain {
    policies: Vec<Arc<dyn PeerAdmission>>,
}

impl AdmissionChain {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// This chain with `policy` appended, asked after every policy before it.
    #[must_use]
    pub fn then(mut self, policy: Arc<dyn PeerAdmission>) -> Self {
        self.policies.push(policy);
        self
    }
}

impl std::fmt::Debug for AdmissionChain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdmissionChain")
            .field("policies", &self.policies.len())
            .finish()
    }
}

impl PeerAdmission for AdmissionChain {
    fn admit(&self, request: &AdmissionRequest<'_>) -> Result<Admitted, Refusal> {
        let mut policies = self.policies.iter();
        let first = policies.next().ok_or(Refusal::Unregistered)?;
        let mut admitted = first.admit(request)?;
        for policy in policies {
            let next = policy.admit(request)?;
            admitted.clearance = admitted.clearance.min(next.clearance);
            if admitted.principal.is_none() {
                admitted.principal = next.principal;
            }
            admitted.class = admitted.class.or(next.class);
            admitted.holds.absorb(next.holds);
        }
        Ok(admitted)
    }
}

/// Another policy's admissions, each naming the class of traffic its
/// session carries: the class registered for its principal, or `unnamed`
/// for a principal with none registered and for a peer without a
/// principal. An admission that already names a class keeps it.
pub struct Classed {
    policy: Arc<dyn PeerAdmission>,
    by_principal: HashMap<Arc<str>, Class>,
    unnamed: Class,
}

impl Classed {
    /// `policy`'s admissions, carrying `unnamed` unless registered
    /// otherwise ([`Self::carrying`]).
    #[must_use]
    pub fn new(policy: Arc<dyn PeerAdmission>, unnamed: Class) -> Self {
        Self { policy, by_principal: HashMap::new(), unnamed }
    }

    /// This policy, sessions of `principal` carrying `class`.
    #[must_use]
    pub fn carrying(mut self, principal: &str, class: Class) -> Self {
        self.by_principal.insert(Arc::from(principal), class);
        self
    }
}

impl std::fmt::Debug for Classed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Classed")
            .field("by_principal", &self.by_principal)
            .field("unnamed", &self.unnamed)
            .finish_non_exhaustive()
    }
}

impl PeerAdmission for Classed {
    fn admit(&self, request: &AdmissionRequest<'_>) -> Result<Admitted, Refusal> {
        let mut admitted = self.policy.admit(request)?;
        if admitted.class.is_none() {
            let registered = admitted.principal.as_ref().and_then(|principal| self.by_principal.get(principal));
            admitted.class = Some(registered.copied().unwrap_or(self.unnamed));
        }
        Ok(admitted)
    }
}

/// Admit any key from a process of the listener's own user, up to
/// `clearance`, with no principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SameUid {
    pub clearance: Clearance,
}

impl PeerAdmission for SameUid {
    fn admit(&self, request: &AdmissionRequest<'_>) -> Result<Admitted, Refusal> {
        if !request.peers.same_uid() {
            return Err(Refusal::UidDisallowed);
        }
        Ok(Admitted::new(self.clearance, None))
    }
}

/// A registered peer: its keys, its clearance and its generation.
///
/// Internal registry state: it carries no serialization and is never sent
/// to a peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    /// The peer's current static public key.
    pub current_key: [u8; 32],
    /// The key a rotation in progress moves to. Both keys are admitted
    /// until [`Registry::finalize_rotation`].
    pub pending_key: Option<[u8; 32]>,
    /// The most clearance a session of this peer may agree.
    pub clearance: Clearance,
    /// The time from which neither key is admitted; `None` never expires.
    /// A rotation keeps it; [`Registry::expire_at`] sets it.
    pub not_after: Option<SystemTime>,
    /// Counted up by every finalized rotation; a registration replacing a
    /// revoked one takes the next generation, so a rotation begun before a
    /// revocation can tell it was overtaken ([`Registry::generations`]).
    pub generation: u64,
}

/// The registrations and their key index.
///
/// Invariant: every `(key, name)` in `by_key` has `by_name[name]` whose
/// current or pending key is `key`, and every current and pending key of
/// every registration is in `by_key`.
#[derive(Debug, Default)]
struct Entries {
    by_name: HashMap<Arc<str>, Registration>,
    by_key: HashMap<[u8; 32], Arc<str>>,
}

impl Entries {
    fn unindex(&mut self, registration: &Registration) {
        self.by_key.remove(&registration.current_key);
        if let Some(pending) = registration.pending_key {
            self.by_key.remove(&pending);
        }
    }

    fn debug_assert_consistent(&self) {
        #[cfg(debug_assertions)]
        {
            for (key, name) in &self.by_key {
                let registration = self
                    .by_name
                    .get(name)
                    .unwrap_or_else(|| panic!("key index names a missing registration: {name}"));
                assert!(
                    registration.current_key == *key || registration.pending_key == Some(*key),
                    "key index entry for {name} matches neither its current nor its pending key"
                );
            }
            for (name, registration) in &self.by_name {
                assert_eq!(
                    self.by_key.get(&registration.current_key),
                    Some(name),
                    "current key of {name} missing from the key index"
                );
                if let Some(pending) = &registration.pending_key {
                    assert_eq!(
                        self.by_key.get(pending),
                        Some(name),
                        "pending key of {name} missing from the key index"
                    );
                }
            }
        }
    }
}

/// Registered peers by name, admitted by key.
///
/// Shared between the server's admission and the application that issues,
/// rotates and revokes keys: every method takes `&self`.
///
/// A dialler must run as the listener's user. A registered key is admitted
/// at its registration's clearance with the registration's name as
/// principal, unless the registration expired at or before the time of
/// admission; any other key at `unregistered` with no principal, or refused
/// when `unregistered` is `None` (client authentication mandatory).
#[derive(Debug)]
pub struct Registry {
    entries: RwLock<Entries>,
    unregistered: Option<Clearance>,
}

impl Registry {
    /// An empty registry admitting unregistered keys at `unregistered`, or
    /// refusing them when `None`.
    #[must_use]
    pub fn new(unregistered: Option<Clearance>) -> Self {
        Self {
            entries: RwLock::new(Entries::default()),
            unregistered,
        }
    }

    /// Register `name` with `key` at `clearance` under `generation`: 0 when
    /// the key is first issued, the revoked registration's generation plus
    /// one when it is reissued. Replaces any registration of `name`, its
    /// current and pending keys alike. A key another name holds is moved to
    /// `name`, leaving that name without it.
    pub fn register(&self, name: &str, key: [u8; 32], clearance: Clearance, generation: u64) {
        let mut entries = self.entries.write();
        if let Some(previous) = entries.by_name.remove(name) {
            entries.unindex(&previous);
        }
        if let Some(holder) = entries.by_key.get(&key).cloned() {
            Self::release_key(&mut entries, &holder, &key);
        }
        let name: Arc<str> = Arc::from(name);
        entries.by_name.insert(
            Arc::clone(&name),
            Registration {
                current_key: key,
                pending_key: None,
                clearance,
                not_after: None,
                generation,
            },
        );
        entries.by_key.insert(key, name);
        entries.debug_assert_consistent();
    }

    /// Take `key` from `holder`: a pending key is cleared; a current key
    /// revokes the registration, its pending key with it.
    fn release_key(entries: &mut Entries, holder: &Arc<str>, key: &[u8; 32]) {
        let Some(registration) = entries.by_name.get_mut(holder) else {
            return;
        };
        if registration.pending_key == Some(*key) {
            registration.pending_key = None;
            entries.by_key.remove(key);
        } else if let Some(registration) = entries.by_name.remove(holder) {
            entries.unindex(&registration);
        }
    }

    /// Begin a rotation of `name` to `key`: both its current key and `key`
    /// are admitted, at its clearance, until [`Self::finalize_rotation`]. A
    /// pending key already present is replaced. False when `name` is not
    /// registered, `key` is held by another name or is `name`'s current
    /// key, or `name`'s generation cannot count up.
    pub fn register_pending(&self, name: &str, key: [u8; 32]) -> bool {
        let mut entries = self.entries.write();
        match entries.by_key.get(&key) {
            Some(holder) if &**holder != name => return false,
            _ => {}
        }
        let Some((name, registration)) = entries.by_name.get_key_value(name) else {
            return false;
        };
        if registration.current_key == key || registration.generation == u64::MAX {
            return false;
        }
        let name = Arc::clone(name);
        let replaced = registration.pending_key;
        if let Some(old) = replaced.filter(|old| *old != key) {
            entries.by_key.remove(&old);
        }
        if let Some(registration) = entries.by_name.get_mut(&name) {
            registration.pending_key = Some(key);
        }
        entries.by_key.insert(key, name);
        entries.debug_assert_consistent();
        true
    }

    /// Finish the rotation of `name`: its pending key becomes its current
    /// key, the old key is no longer admitted, and its generation counts
    /// up. False when `name` is not registered, has no pending key, or its
    /// generation cannot count up.
    pub fn finalize_rotation(&self, name: &str) -> bool {
        let mut entries = self.entries.write();
        let Some(registration) = entries.by_name.get_mut(name) else {
            return false;
        };
        let Some(generation) = registration.generation.checked_add(1) else {
            return false;
        };
        let Some(next) = registration.pending_key.take() else {
            return false;
        };
        let previous = registration.current_key;
        registration.current_key = next;
        registration.generation = generation;
        entries.by_key.remove(&previous);
        entries.debug_assert_consistent();
        true
    }

    /// Expire `name` at `not_after`, or never with `None`: from that time
    /// neither of its keys is admitted. False when `name` is not registered.
    pub fn expire_at(&self, name: &str, not_after: Option<SystemTime>) -> bool {
        let mut entries = self.entries.write();
        let Some(registration) = entries.by_name.get_mut(name) else {
            return false;
        };
        registration.not_after = not_after;
        true
    }

    /// Revoke `name`: its registration and both its keys are removed at
    /// once. Returns the removed registration, whose generation a reissued
    /// registration continues.
    pub fn revoke(&self, name: &str) -> Option<Registration> {
        let mut entries = self.entries.write();
        let registration = entries.by_name.remove(name)?;
        entries.unindex(&registration);
        entries.debug_assert_consistent();
        Some(registration)
    }

    /// The name and registration holding `key`, current or pending.
    #[must_use]
    pub fn lookup(&self, key: &[u8; 32]) -> Option<(Arc<str>, Registration)> {
        let entries = self.entries.read();
        let name = entries.by_key.get(key)?;
        let registration = entries.by_name.get(name)?.clone();
        Some((Arc::clone(name), registration))
    }

    /// The registration of `name`.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<Registration> {
        self.entries.read().by_name.get(name).cloned()
    }

    /// Every registered name with its generation: taken when a rotation
    /// begins, so its finalization can skip a peer revoked and reissued in
    /// the meantime.
    #[must_use]
    pub fn generations(&self) -> HashMap<Arc<str>, u64> {
        self.entries
            .read()
            .by_name
            .iter()
            .map(|(name, registration)| (Arc::clone(name), registration.generation))
            .collect()
    }
}

impl PeerAdmission for Registry {
    fn admit(&self, request: &AdmissionRequest<'_>) -> Result<Admitted, Refusal> {
        if !request.peers.same_uid() {
            return Err(Refusal::UidDisallowed);
        }
        // Decided under the read lock from the two fields the decision
        // reads: the registration is not copied out for it.
        let entries = self.entries.read();
        let registered = entries.by_key.get(request.remote_static).and_then(|name| Some((name, entries.by_name.get(name)?)));
        match registered {
            Some((_, registration)) if registration.not_after.is_some_and(|end| end <= request.now) => Err(Refusal::Expired),
            Some((name, registration)) => Ok(Admitted::new(registration.clearance, Some(Arc::clone(name)))),
            None => self.unregistered.map(|clearance| Admitted::new(clearance, None)).ok_or(Refusal::Unregistered),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Handshake;
    use crate::v4::crypto::noise::generate_keypair;
    use crate::v4::session::handshake::{HandshakeConfig, HandshakeError};
    use crate::v4::wire::capability::CapabilityBits;

    const LOCAL: PeerCredentials = PeerCredentials { pid: Some(100), uid: 1000 };
    const SAME: PeerCredentials = PeerCredentials { pid: Some(200), uid: 1000 };
    const OTHER: PeerCredentials = PeerCredentials { pid: Some(300), uid: 1001 };

    fn pair(remote: PeerCredentials) -> PeerPair {
        PeerPair { local: LOCAL, remote }
    }

    /// The time of admission the policy tests decide at.
    fn now() -> SystemTime {
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000)
    }

    fn request(key: &[u8; 32], remote: PeerCredentials) -> AdmissionRequest<'_> {
        AdmissionRequest {
            remote_static: key,
            peer_id: peer_id_of(key),
            peers: pair(remote),
            now: now(),
        }
    }

    /// A registry refusing unregistered keys, holding `daemon-wm` at
    /// Internal under `[0xAA; 32]`, generation 0.
    fn with_wm() -> Registry {
        let registry = Registry::new(None);
        registry.register("daemon-wm", [0xAA; 32], Clearance::Internal, 0);
        registry
    }

    fn config(clearance: Clearance) -> HandshakeConfig {
        HandshakeConfig::new(CapabilityBits::MANDATORY_V1, clearance)
    }

    #[test]
    fn same_uid_admits_the_listeners_user_at_its_ceiling() {
        let policy = SameUid { clearance: Clearance::Confidential };
        let admitted = policy.admit(&request(&[1; 32], SAME)).unwrap();
        assert_eq!(admitted.clearance, Clearance::Confidential);
        assert_eq!(admitted.principal, None);
        assert_eq!(policy.admit(&request(&[1; 32], OTHER)), Err(Refusal::UidDisallowed));
    }

    #[test]
    fn a_registered_key_is_admitted_by_name_at_its_clearance() {
        let registry = with_wm();
        let admitted = registry.admit(&request(&[0xAA; 32], SAME)).unwrap();
        assert_eq!(admitted.clearance, Clearance::Internal);
        assert_eq!(admitted.principal.as_deref(), Some("daemon-wm"));
    }

    #[test]
    fn an_unregistered_key_follows_the_unregistered_policy() {
        assert_eq!(with_wm().admit(&request(&[0xBB; 32], SAME)), Err(Refusal::Unregistered));
        let open = Registry::new(Some(Clearance::Public));
        let admitted = open.admit(&request(&[0xBB; 32], SAME)).unwrap();
        assert_eq!(admitted.clearance, Clearance::Public);
        assert_eq!(admitted.principal, None);
    }

    #[test]
    fn another_user_is_refused_even_with_a_registered_key() {
        assert_eq!(with_wm().admit(&request(&[0xAA; 32], OTHER)), Err(Refusal::UidDisallowed));
    }

    #[test]
    fn a_chain_takes_the_lowest_clearance_and_the_first_principal() {
        let chain = AdmissionChain::new()
            .then(Arc::new(SameUid { clearance: Clearance::Secret }))
            .then(Arc::new(with_wm()))
            .then(Arc::new(SameUid { clearance: Clearance::Confidential }));
        let admitted = chain.admit(&request(&[0xAA; 32], SAME)).unwrap();
        assert_eq!(admitted.clearance, Clearance::Internal);
        assert_eq!(admitted.principal.as_deref(), Some("daemon-wm"));
    }

    #[test]
    fn a_classed_policy_names_the_class_registered_for_the_principal() {
        let classed = Classed::new(Arc::new(Registry::new(Some(Clearance::Public))), Class::Background)
            .carrying("daemon-wm", Class::Realtime);
        assert_eq!(classed.admit(&request(&[0xBB; 32], SAME)).unwrap().class, Some(Class::Background), "no principal");

        let named = Classed::new(Arc::new(with_wm()), Class::Background);
        assert_eq!(named.admit(&request(&[0xAA; 32], SAME)).unwrap().class, Some(Class::Background), "none registered");
        let named = named.carrying("daemon-wm", Class::Realtime);
        assert_eq!(named.admit(&request(&[0xAA; 32], SAME)).unwrap().class, Some(Class::Realtime));
        assert_eq!(named.admit(&request(&[0xAA; 32], OTHER)), Err(Refusal::UidDisallowed), "a refusal is the policy's");
    }

    #[test]
    fn a_chain_takes_the_first_class_any_policy_names() {
        let unclassed = SameUid { clearance: Clearance::Secret };
        assert_eq!(unclassed.admit(&request(&[0xAA; 32], SAME)).unwrap().class, None);
        let chain = AdmissionChain::new()
            .then(Arc::new(unclassed))
            .then(Arc::new(Classed::new(Arc::new(with_wm()), Class::Bulk)))
            .then(Arc::new(Classed::new(Arc::new(unclassed), Class::Realtime)));
        assert_eq!(chain.admit(&request(&[0xAA; 32], SAME)).unwrap().class, Some(Class::Bulk));
    }

    #[test]
    fn a_chain_refuses_at_its_first_refusal_and_when_empty() {
        let chain = AdmissionChain::new()
            .then(Arc::new(SameUid { clearance: Clearance::Secret }))
            .then(Arc::new(with_wm()));
        assert_eq!(chain.admit(&request(&[0xBB; 32], SAME)), Err(Refusal::Unregistered));
        assert_eq!(chain.admit(&request(&[0xAA; 32], OTHER)), Err(Refusal::UidDisallowed));
        assert_eq!(
            AdmissionChain::new().admit(&request(&[0xAA; 32], SAME)),
            Err(Refusal::Unregistered)
        );
    }

    #[test]
    fn a_registration_is_refused_from_its_expiry() {
        let registry = with_wm();
        let second = std::time::Duration::from_secs(1);
        assert!(registry.expire_at("daemon-wm", Some(now() + second)));
        assert!(registry.admit(&request(&[0xAA; 32], SAME)).is_ok());
        assert!(registry.expire_at("daemon-wm", Some(now())));
        assert_eq!(registry.admit(&request(&[0xAA; 32], SAME)), Err(Refusal::Expired));
        // A rotation keeps the expiry, for both keys.
        assert!(registry.register_pending("daemon-wm", [0xBB; 32]));
        assert_eq!(registry.admit(&request(&[0xBB; 32], SAME)), Err(Refusal::Expired));
        assert!(registry.expire_at("daemon-wm", None));
        assert!(registry.admit(&request(&[0xBB; 32], SAME)).is_ok());
        assert!(!registry.expire_at("missing", None));
    }

    #[test]
    fn a_tally_counts_held_slots_and_releases_them_on_drop() {
        let tally = Tally::new();
        let key = SlotKey::Uid(1000);
        let first = tally.try_hold(key.clone(), 2).unwrap();
        let second = tally.try_hold(key.clone(), 2).unwrap();
        assert!(tally.try_hold(key.clone(), 2).is_none());
        assert_eq!(tally.held(&key), 2);
        drop(first);
        assert_eq!(tally.held(&key), 1);
        let third = tally.try_hold(key.clone(), 2).unwrap();
        drop((second, third));
        assert_eq!(tally.held(&key), 0);
        assert!(tally.holders.lock().by_key.is_empty());
        assert!(tally.try_hold(key.clone(), 0).is_none());
        assert!(tally.holders.lock().by_key.is_empty());
    }

    #[test]
    fn superseding_ends_the_oldest_holders_and_counts_the_newest() {
        let tally = Tally::new();
        let key = SlotKey::Principal("daemon-wm".into());
        let first = tally.hold_superseding(key.clone(), 2).unwrap();
        let second = tally.hold_superseding(key.clone(), 2).unwrap();
        assert!(!first.is_superseded());
        let third = tally.hold_superseding(key.clone(), 2).unwrap();
        assert!(first.is_superseded(), "the oldest gives way");
        assert!(!second.is_superseded() && !third.is_superseded());
        assert_eq!(tally.held(&key), 2);
        // A superseded slot no longer counts, so its drop changes nothing.
        drop(first);
        assert_eq!(tally.held(&key), 2);
        drop((second, third));
        assert!(tally.holders.lock().by_key.is_empty());
        assert!(tally.hold_superseding(key, 0).is_none());
    }

    #[tokio::test]
    async fn holds_complete_superseded_when_a_slot_is_superseded() {
        let tally = Tally::new();
        let key = SlotKey::Peer([7; 32]);
        let mut holds = Holds::default();
        holds.push(tally.hold_superseding(key.clone(), 1).unwrap());
        let waiting = tokio::time::timeout(std::time::Duration::from_millis(50), holds.superseded()).await;
        assert!(waiting.is_err(), "nothing superseded yet");
        let _newer = tally.hold_superseding(key, 1).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(1), holds.superseded())
            .await
            .expect("superseded completes");
        let none = Holds::default();
        let never = tokio::time::timeout(std::time::Duration::from_millis(50), none.superseded()).await;
        assert!(never.is_err(), "empty holds are never superseded");
    }

    #[test]
    fn a_superseding_quota_admits_a_restarted_peer_and_ends_its_predecessor() {
        let quota = Quota::superseding(Arc::new(with_wm()), 1);
        let predecessor = quota.admit(&request(&[0xAA; 32], SAME)).unwrap();
        let restarted = quota.admit(&request(&[0xAA; 32], SAME)).unwrap();
        assert!(predecessor.holds.0[0].is_superseded());
        assert!(!restarted.holds.0[0].is_superseded());
        assert_eq!(quota.held(&SlotKey::Principal("daemon-wm".into())), 1);
    }

    #[test]
    fn a_principal_given_a_number_of_its_own_is_held_to_it_and_the_others_to_the_quotas() {
        let registry = with_wm();
        registry.register("user", [0xBB; 32], Clearance::Secret, 0);
        let quota = Quota::superseding(Arc::new(registry), 1).holding("user", 2);

        let first = quota.admit(&request(&[0xBB; 32], SAME)).unwrap();
        let second = quota.admit(&request(&[0xBB; 32], SAME)).unwrap();
        assert!(!first.holds.0[0].is_superseded() && !second.holds.0[0].is_superseded(), "two at once, neither ended");
        assert_eq!(quota.held(&SlotKey::Principal("user".into())), 2);
        let third = quota.admit(&request(&[0xBB; 32], SAME)).unwrap();
        assert!(first.holds.0[0].is_superseded(), "its own number is still a number");
        assert!(!second.holds.0[0].is_superseded() && !third.holds.0[0].is_superseded());

        // A principal given none is held to the quota's.
        let predecessor = quota.admit(&request(&[0xAA; 32], SAME)).unwrap();
        let _restarted = quota.admit(&request(&[0xAA; 32], SAME)).unwrap();
        assert!(predecessor.holds.0[0].is_superseded());
    }

    #[test]
    fn a_rotation_to_the_current_key_or_past_the_last_generation_is_refused() {
        let registry = with_wm();
        assert!(!registry.register_pending("daemon-wm", [0xAA; 32]));
        assert_eq!(registry.find("daemon-wm").unwrap().pending_key, None);
        registry.register("daemon-old", [0xEE; 32], Clearance::Internal, u64::MAX);
        assert!(!registry.register_pending("daemon-old", [0xEF; 32]));
        // A pending key set before the generation ran out cannot finalize past it.
        registry.register("daemon-edge", [0x10; 32], Clearance::Internal, u64::MAX - 1);
        assert!(registry.register_pending("daemon-edge", [0x11; 32]));
        assert!(registry.finalize_rotation("daemon-edge"));
        assert_eq!(registry.find("daemon-edge").unwrap().generation, u64::MAX);
        assert!(!registry.register_pending("daemon-edge", [0x12; 32]));
        assert!(registry.lookup(&[0x11; 32]).is_some());
    }

    #[test]
    fn a_quota_counts_sessions_per_principal_and_per_unnamed_peer() {
        let registry = Registry::new(Some(Clearance::Public));
        registry.register("daemon-wm", [0xAA; 32], Clearance::Internal, 0);
        assert!(registry.register_pending("daemon-wm", [0xBB; 32]));
        let quota = Quota::new(Arc::new(registry), 1);

        // Both keys of a rotation count against the one principal.
        let held = quota.admit(&request(&[0xAA; 32], SAME)).unwrap();
        assert_eq!(held.holds.keys().collect::<Vec<_>>(), [&SlotKey::Principal("daemon-wm".into())]);
        assert_eq!(
            quota.admit(&request(&[0xBB; 32], SAME)),
            Err(Refusal::QuotaExhausted)
        );

        // An unnamed peer counts by its peer id, apart from the principal.
        let unnamed = quota.admit(&request(&[0xCC; 32], SAME)).unwrap();
        assert_eq!(quota.held(&SlotKey::Peer(peer_id_of(&[0xCC; 32]))), 1);
        assert_eq!(quota.admit(&request(&[0xCC; 32], SAME)), Err(Refusal::QuotaExhausted));

        // A session's end releases its slot.
        drop((held, unnamed));
        assert!(quota.admit(&request(&[0xBB; 32], SAME)).is_ok());
        // The inner policy's refusal takes no slot.
        assert_eq!(quota.admit(&request(&[0xAA; 32], OTHER)), Err(Refusal::UidDisallowed));
        assert_eq!(quota.held(&SlotKey::Principal("daemon-wm".into())), 0);
    }

    #[test]
    fn a_chain_holds_every_slot_and_a_later_refusal_releases_them() {
        let quota = Arc::new(Quota::new(Arc::new(with_wm()), 4));
        let chain = AdmissionChain::new()
            .then(Arc::clone(&quota) as Arc<dyn PeerAdmission>)
            .then(Arc::new(SameUid { clearance: Clearance::Secret }));
        let principal = SlotKey::Principal("daemon-wm".into());
        let admitted = chain.admit(&request(&[0xAA; 32], SAME)).unwrap();
        assert_eq!(admitted.holds.len(), 1);
        assert_eq!(quota.held(&principal), 1);
        drop(admitted);
        assert_eq!(quota.held(&principal), 0);

        let refusing = AdmissionChain::new()
            .then(Arc::clone(&quota) as Arc<dyn PeerAdmission>)
            .then(Arc::new(Registry::new(None)));
        assert_eq!(refusing.admit(&request(&[0xAA; 32], SAME)), Err(Refusal::Unregistered));
        assert_eq!(quota.held(&principal), 0);
    }

    #[test]
    fn an_observed_policy_reports_the_peer_it_was_asked_about_and_its_refusal() {
        let observed = Observed::new(Arc::new(with_wm()));
        assert_eq!(observed.peer_id(), None);
        assert_eq!(observed.refusal(), None);
        assert!(observed.admit(&request(&[0xAA; 32], SAME)).is_ok());
        assert_eq!(observed.peer_id(), Some(peer_id_of(&[0xAA; 32])));
        assert_eq!(observed.refusal(), None);
        assert_eq!(observed.admit(&request(&[0xBB; 32], SAME)), Err(Refusal::Unregistered));
        assert_eq!(observed.peer_id(), Some(peer_id_of(&[0xBB; 32])));
        assert_eq!(observed.refusal(), Some(Refusal::Unregistered));
    }

    #[test]
    fn register_replaces_both_keys_of_the_name() {
        let registry = with_wm();
        assert!(registry.register_pending("daemon-wm", [0xBB; 32]));
        registry.register("daemon-wm", [0xCC; 32], Clearance::Secret, 4);
        assert!(registry.lookup(&[0xAA; 32]).is_none());
        assert!(registry.lookup(&[0xBB; 32]).is_none());
        let (name, registration) = registry.lookup(&[0xCC; 32]).unwrap();
        assert_eq!(&*name, "daemon-wm");
        assert_eq!(registration.clearance, Clearance::Secret);
        assert_eq!(registration.generation, 4);
    }

    #[test]
    fn registering_a_held_key_moves_it_to_the_new_name() {
        let registry = with_wm();
        registry.register("daemon-input", [0xAA; 32], Clearance::Public, 0);
        assert!(registry.find("daemon-wm").is_none());
        assert_eq!(&*registry.lookup(&[0xAA; 32]).unwrap().0, "daemon-input");
    }

    #[test]
    fn a_rotation_admits_both_keys_until_it_is_finalized() {
        let registry = with_wm();
        assert!(registry.register_pending("daemon-wm", [0xBB; 32]));
        for key in [[0xAA; 32], [0xBB; 32]] {
            let admitted = registry.admit(&request(&key, SAME)).unwrap();
            assert_eq!(admitted.principal.as_deref(), Some("daemon-wm"));
            assert_eq!(admitted.clearance, Clearance::Internal);
        }
        assert!(registry.finalize_rotation("daemon-wm"));
        assert_eq!(registry.admit(&request(&[0xAA; 32], SAME)), Err(Refusal::Unregistered));
        let registration = registry.find("daemon-wm").unwrap();
        assert_eq!(registration.current_key, [0xBB; 32]);
        assert_eq!(registration.pending_key, None);
        assert_eq!(registration.generation, 1);
    }

    #[test]
    fn a_second_pending_key_replaces_the_first() {
        let registry = with_wm();
        registry.register_pending("daemon-wm", [0xBB; 32]);
        registry.register_pending("daemon-wm", [0xCC; 32]);
        assert!(registry.lookup(&[0xBB; 32]).is_none());
        assert!(registry.lookup(&[0xCC; 32]).is_some());
        assert!(registry.lookup(&[0xAA; 32]).is_some());
    }

    #[test]
    fn a_pending_key_held_by_another_name_is_refused() {
        let registry = with_wm();
        registry.register("daemon-input", [0xDD; 32], Clearance::Public, 0);
        assert!(!registry.register_pending("daemon-wm", [0xDD; 32]));
        assert!(!registry.register_pending("missing", [0xEE; 32]));
        assert_eq!(&*registry.lookup(&[0xDD; 32]).unwrap().0, "daemon-input");
    }

    #[test]
    fn finalizing_without_a_pending_key_changes_nothing() {
        let registry = with_wm();
        assert!(!registry.finalize_rotation("daemon-wm"));
        assert!(!registry.finalize_rotation("missing"));
        assert_eq!(registry.find("daemon-wm").unwrap().generation, 0);
        registry.register_pending("daemon-wm", [0xBB; 32]);
        assert!(registry.finalize_rotation("daemon-wm"));
        assert!(!registry.finalize_rotation("daemon-wm"));
        assert_eq!(registry.find("daemon-wm").unwrap().generation, 1);
    }

    #[test]
    fn revocation_removes_both_keys_and_keeps_the_generation() {
        let registry = with_wm();
        registry.register_pending("daemon-wm", [0xBB; 32]);
        registry.finalize_rotation("daemon-wm");
        registry.register_pending("daemon-wm", [0xCC; 32]);
        let revoked = registry.revoke("daemon-wm").unwrap();
        assert_eq!(revoked.generation, 1);
        for key in [[0xAA; 32], [0xBB; 32], [0xCC; 32]] {
            assert!(registry.lookup(&key).is_none());
        }
        assert!(registry.revoke("daemon-wm").is_none());
        registry.register("daemon-wm", [0xDD; 32], Clearance::Internal, revoked.generation + 1);
        assert_eq!(registry.find("daemon-wm").unwrap().generation, 2);
    }

    #[test]
    fn generations_name_every_registration() {
        let registry = with_wm();
        registry.register("daemon-secrets", [0xBB; 32], Clearance::Secret, 0);
        registry.register_pending("daemon-wm", [0xCC; 32]);
        registry.finalize_rotation("daemon-wm");
        let generations = registry.generations();
        assert_eq!(generations.len(), 2);
        assert_eq!(generations[&Arc::<str>::from("daemon-wm")], 1);
        assert_eq!(generations[&Arc::<str>::from("daemon-secrets")], 0);
    }

    #[tokio::test]
    async fn the_handshake_binds_the_peer_id_and_principal_to_the_noise_key() {
        let dialler = generate_keypair().unwrap();
        let mut key = [0u8; 32];
        key.copy_from_slice(&dialler.public);
        let registry = Registry::new(None);
        registry.register("daemon-wm", key, Clearance::Confidential, 0);
        let (d, l) = Handshake::admitting(config(Clearance::Secret), config(Clearance::TopSecret), &registry)
            .dialler_keypair(dialler)
            .peers(pair(SAME))
            .run()
            .await
            .established();
        assert_eq!(l.remote_peer_id, peer_id_of(&key));
        assert_eq!(l.principal.as_deref(), Some("daemon-wm"));
        // The lowest of the listener's, the dialler's and the registration's.
        assert_eq!(l.agreed_clearance, Clearance::Confidential);
        assert_eq!(d.agreed_clearance, Clearance::Confidential);
        assert_eq!(d.principal, None);
        assert_eq!(d.remote_peer_id, l.local_peer_id);
    }

    #[tokio::test]
    async fn an_unregistered_key_is_refused_before_the_listener_answers() {
        let registry = with_wm();
        let (d, l) = Handshake::admitting(config(Clearance::Internal), config(Clearance::Internal), &registry)
            .peers(pair(SAME))
            .run()
            .await
            .answered();
        assert!(matches!(l, Err(HandshakeError::PeerUnregistered)), "{l:?}");
        // The dialler never receives msg2: the connection closes under it.
        assert!(d.is_err(), "{d:?}");
    }

    #[tokio::test]
    async fn another_user_is_refused_before_the_listener_answers() {
        let policy = SameUid { clearance: Clearance::TopSecret };
        let (d, l) = Handshake::admitting(config(Clearance::Internal), config(Clearance::Internal), &policy)
            .peers(pair(OTHER))
            .run()
            .await
            .answered();
        assert!(matches!(l, Err(HandshakeError::PeerUidDisallowed)), "{l:?}");
        assert!(d.is_err(), "{d:?}");
    }

    #[tokio::test]
    async fn a_session_holds_its_quota_slot_until_its_result_is_dropped() {
        let dialler = generate_keypair().unwrap();
        let quota = Quota::new(Arc::new(SameUid { clearance: Clearance::Internal }), 1);
        let peer = SlotKey::Peer(peer_id_of(&dialler.public));
        let (_d, l) = Handshake::admitting(config(Clearance::Internal), config(Clearance::Internal), &quota)
            .dialler_keypair(dialler)
            .peers(pair(SAME))
            .run()
            .await
            .established();
        assert_eq!(l.holds.len(), 1);
        assert_eq!(quota.held(&peer), 1);
        drop(l);
        assert_eq!(quota.held(&peer), 0);
    }

    #[tokio::test]
    async fn a_dialler_at_its_quota_is_refused_before_the_listener_answers() {
        let dialler = generate_keypair().unwrap();
        let mut key = [0u8; 32];
        key.copy_from_slice(&dialler.public);
        let quota = Quota::new(Arc::new(SameUid { clearance: Clearance::Internal }), 1);
        let _held = quota.admit(&request(&key, SAME)).unwrap();
        let (d, l) = Handshake::admitting(config(Clearance::Internal), config(Clearance::Internal), &quota)
            .dialler_keypair(dialler)
            .peers(pair(SAME))
            .run()
            .await
            .answered();
        assert!(matches!(l, Err(HandshakeError::PeerQuotaExhausted)), "{l:?}");
        assert!(d.is_err(), "{d:?}");
    }
}
