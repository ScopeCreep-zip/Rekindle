//! The friend and 1:1 operations' Host (plan E2.1): one implementation of
//! `rekindle_transport::operations::friend::FriendHost` over the
//! [`DaemonContext`], used by both hosts. The friend presence adapter
//! (`presence`) and the maintenance task (`maintenance`) run over it too.

pub(crate) mod creator_round;
mod inbox_watch;
mod maintenance;
mod participant;
mod presence;
mod rendezvous_watch;
mod watch;

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::{Mutex, RwLock};
use rekindle_ipc::protocol::{friend, FriendRequest, IpcRequest};
use rekindle_records::lease::LeaseId;
use rekindle_transport::operations::friend::watch_retry::WatchTarget;
use rekindle_transport::operations::friend::{
    BackendHold, FriendError, FriendHost, FriendStores, ParticipantGate,
};
use rekindle_transport::{Session, TransportNode};
use rekindle_types::epoch::Epoch;
use rekindle_types::friend_store::FriendStore;
use rekindle_types::hybrid_time::{HybridTime, ReceivedTime, TimeScope};
use rekindle_types::intent::IntentKind;
use rekindle_types::subscription_events::SubscriptionEvent;
use zeroize::Zeroizing;

use crate::daemon::dispatch::DaemonContext;
use crate::host::backend_hold::HoldRefused;

pub(crate) use maintenance::{
    start as start_maintenance, start_prekeys as start_prekey_maintenance,
};
pub(crate) use watch::watch_friends;

/// Each watched friend's profile and participant-record leases (a watch
/// that failed is re-opened when the network comes back).
///
/// Ordered maps: `heal` reads every friend's profile in the map's order,
/// and each read draws on the node's network. A `HashMap`'s order comes
/// from its per-instance `RandomState` keys, not from any seed, so two
/// runs of one netsim seed read the friends in two orders and split the
/// trace (finding RK3f; one seed, one trace, plan C9.3, as RK1's
/// `OrderedWatch` fixed tokio's drawn wake order). Keyed by friend (or
/// record) key, every host walks them in one order.
#[derive(Default)]
pub struct FriendWatches {
    leases: Mutex<BTreeMap<String, LeaseId>>,
    /// Each open invite's request inbox lease, by record key (plan E2.5).
    inboxes: Mutex<BTreeMap<String, LeaseId>>,
    /// Each open request's reply inbox lease, by record key (plan RV2).
    replies: Mutex<BTreeMap<String, LeaseId>>,
    /// Our friend code's request inbox lease, by record key (plan RV2e).
    codes: Mutex<BTreeMap<String, LeaseId>>,
    /// Our watched column of each group's rendezvous record, by record key
    /// (plan decision 67 item 3).
    rendezvous: Mutex<BTreeMap<String, rendezvous_watch::HeldColumn>>,
    /// The code slot's roll budget (plan RV2e): a route's bucket, since a
    /// roll costs a record create and two writes, as a route costs a
    /// creation. Read from the identity's database at unlock with the save
    /// each spend calls (`host::route_budget`), so a restart never refills
    /// it; `None` (no roll paid for) until then or when its row is
    /// unreadable.
    code_rolls: Mutex<
        Option<(
            rekindle_route::budget::RouteBudget,
            rekindle_records::port::SaveBudget,
        )>,
    >,
    /// Each friend's participant record (key, lease), by friend (plan E2.5).
    participants: Mutex<BTreeMap<String, (String, LeaseId)>>,
    /// Whether the network was ready at its last change.
    network_ready: std::sync::atomic::AtomicBool,
}

/// How long an unissued code slot waits before it is attempted again
/// (plan RV2e): the network missed its create or writes.
pub(crate) const CODE_SLOT_RETRY: std::time::Duration = std::time::Duration::from_secs(60);

/// The Host, as the friend operations see it.
#[derive(Clone)]
pub struct HostFriends {
    ctx: Arc<DaemonContext>,
}

impl HostFriends {
    /// Forget the saved dm writers of conversations that ended
    /// (`participant::sweep`).
    pub(crate) async fn sweep_participant_writers(&self) {
        participant::sweep(self).await;
    }

    /// Spend one of the code slot's roll tokens (plan RV2e).
    /// A spend is saved at once; with no budget attached nothing is spent.
    pub(super) fn spend_code_roll(&self) -> bool {
        let now = self.ctx.clock.now_ms();
        let mut rolls = self.ctx.friend_watches.code_rolls.lock();
        let Some((budget, save)) = rolls.as_mut() else {
            return false;
        };
        if !budget.try_spend(now) {
            return false;
        }
        save(budget.state());
        true
    }

    /// Unlock: the identity's stored roll budget and its save (plan RV2e),
    /// or `None` while it is being read or when it cannot be.
    pub(crate) fn set_code_rolls(
        &self,
        rolls: Option<(
            rekindle_route::budget::RouteBudget,
            rekindle_records::port::SaveBudget,
        )>,
    ) {
        *self.ctx.friend_watches.code_rolls.lock() = rolls;
    }

    /// Keep a request inbox's owner keypair in the vault (an invite's, or
    /// one of our requests' reply inboxes, plan RV2).
    fn keep_inbox_owner(&self, record_key: &str, owner_keypair: &str) -> Result<(), FriendError> {
        let guard = self.ctx.vault.lock();
        let vault = guard
            .as_ref()
            .ok_or_else(|| FriendError::NotReady("the vault is locked".to_string()))?;
        let entry = rekindle_vault::typed::owner_keys::OwnerEntry {
            record_key: record_key.to_string(),
            keypair: zeroize::Zeroizing::new(owner_keypair.to_owned()),
        };
        rekindle_vault::typed::owner_keys::persist_inbox_owner(vault, &entry)
            .map_err(|e| FriendError::Failed(format!("inbox owner not saved: {e}")))
    }

    /// Forget a request inbox's owner keypair: the inbox was dropped.
    pub(super) fn forget_inbox_owner(&self, record_key: &str) {
        if let Some(vault) = self.ctx.vault.lock().as_ref() {
            if let Err(e) = rekindle_vault::typed::owner_keys::forget_inbox_owner(vault, record_key)
            {
                tracing::warn!(error = %e, "request inbox owner keypair not forgotten");
            }
        }
    }

    /// The Host over `ctx`.
    pub(crate) fn of(ctx: &DaemonContext) -> Self {
        Self {
            ctx: ctx.this.upgrade().expect("a context in use is alive"),
        }
    }

    pub(crate) fn ctx(&self) -> &DaemonContext {
        &self.ctx
    }
}

#[async_trait::async_trait]
impl FriendHost for HostFriends {
    async fn on_group_ring(
        &self,
        opened: &rekindle_transport::operations::direct::Opened,
        received_at: i64,
    ) -> rekindle_transport::operations::direct::rings::Disposition {
        super::calls::receive(self, opened, received_at).await
    }

    fn revoke_ring_acks(&self, peer: &str) {
        self.ctx.group_rings.ack_permits.revoke_peer(peer);
    }

    fn owned(&self) -> Arc<dyn FriendHost> {
        Arc::new(self.clone())
    }

    fn db(&self) -> Result<rekindle_db::Db, FriendError> {
        self.ctx.db.current().map_err(|_| FriendError::Locked)
    }

    fn session(&self) -> &Arc<RwLock<Option<Session>>> {
        &self.ctx.session
    }

    fn local_party(&self) -> Result<rekindle_db::ratchet::LocalParty, FriendError> {
        let secret = self.identity_secret()?;
        Ok(rekindle_db::ratchet::LocalParty {
            identity: Arc::new(rekindle_crypto::Identity::from_secret_bytes(&secret)),
            // Its draws run on the database's thread: a fork, seeded here in
            // this task's order, keeps a seeded Host's trace fixed.
            rng: Arc::new(rekindle_secrets::forked_random::ForkedRandom::fork(
                self.ctx.rng.as_ref(),
            )),
            now_ms: self.ctx.clock.now_ms_i64(),
        })
    }

    fn identity_secret(&self) -> Result<Zeroizing<[u8; 32]>, FriendError> {
        self.ctx
            .identity_secret()
            .map(Zeroizing::new)
            .ok_or(FriendError::Locked)
    }

    fn node(&self) -> Result<Arc<TransportNode>, FriendError> {
        self.ctx.transport.read().clone().ok_or_else(|| {
            FriendError::NotReady("transport not started — the network is not up yet".to_string())
        })
    }

    fn friend_store(&self) -> Result<Arc<dyn FriendStore>, FriendError> {
        self.ctx
            .friend_store
            .read()
            .clone()
            .map(|store| store as Arc<dyn FriendStore>)
            .ok_or(FriendError::Locked)
    }

    fn stores(&self) -> &FriendStores {
        &self.ctx.friend_stores
    }

    fn outbox(
        &self,
    ) -> Result<Arc<dyn rekindle_transport::operations::dm::outbox::DmOutbox>, FriendError> {
        self.ctx.outbox.dm().ok_or(FriendError::Locked)
    }

    async fn participant_writer(
        &self,
        gate: &ParticipantGate,
    ) -> Result<rekindle_transport::operations::dm::stream::ParticipantWriter, FriendError> {
        participant::writer(self, gate).await
    }

    async fn held_participant_writer(
        &self,
        peer: &str,
    ) -> Result<Option<rekindle_transport::operations::dm::stream::ParticipantWriter>, FriendError>
    {
        participant::held(self, peer).await
    }

    fn group_dm(&self) -> Result<Arc<dyn rekindle_dm::GroupDmDeps>, FriendError> {
        super::group_dm::open(self)
    }

    async fn group_chain_writer(
        &self,
        gate: &ParticipantGate,
        of_held_group: bool,
    ) -> Result<rekindle_transport::operations::dm::stream::ParticipantWriter, FriendError> {
        super::group_dm::chain::writer(self, gate, of_held_group).await
    }

    async fn held_group_chain_writer(
        &self,
        group_id: &str,
    ) -> Result<Option<rekindle_transport::operations::dm::stream::ParticipantWriter>, FriendError>
    {
        super::group_dm::chain::held(self, group_id)
    }

    async fn on_creator_round(
        &self,
        sender: &str,
        frame: rekindle_transport::operations::friend::creator_round::CreatorFrame,
    ) -> bool {
        creator_round::apply(self, sender, frame).await
    }

    fn invisible(&self) -> bool {
        self.ctx.own_presence.status() == rekindle_types::presence::SessionStatus::Invisible
    }

    fn publish(&self, event: SubscriptionEvent) {
        self.ctx.publish_event(event);
    }

    async fn audit(&self, kind: rekindle_audit::AuditKind, detail: serde_json::Value) {
        let (Ok(owner), Ok(db)) = (self.ctx.require_owner(), self.ctx.db.current()) else {
            return;
        };
        crate::host::audit::append(
            &self.ctx.audit_chain,
            &db,
            &self.ctx.vault,
            &owner,
            kind,
            detail,
            self.ctx.clock.now_ms_i64(),
        );
    }

    async fn watch_friend(&self, peer: &str, profile_dht_key: &str) {
        match rekindle_presence::watch_friend(Arc::new(self.clone()), peer, profile_dht_key).await {
            // The presence read is a GET: off the path that set the watch.
            Ok(Some(read)) => self.scope().spawn_or_drop("friend presence read", read),
            Ok(None) => {}
            Err(e) => tracing::trace!(peer = %peer, error = %e, "friend presence not watched"),
        }
        // The profile is held only once its record opened; a failed open is
        // retried on the maintenance tick (`retry_failed_watches`).
        let lease = self.ctx.friend_watches.leases.lock().get(peer).copied();
        let pool = self.node().ok().and_then(|node| node.records());
        let held = lease.zip(pool).and_then(|(lease, pool)| pool.key_of(lease));
        let mut retries = self.ctx.friend_stores.watch_retries.lock();
        if held.as_deref() == Some(profile_dht_key) {
            retries.settled(profile_dht_key);
        } else {
            let target = WatchTarget::Profile {
                peer: peer.to_string(),
            };
            retries.failed(
                profile_dht_key,
                target,
                self.ctx.clock.now_ms(),
                self.ctx.rng.as_ref(),
            );
        }
    }

    async fn read_friend_presence(&self, peer: &str) {
        let record = self
            .ctx
            .session
            .read()
            .as_ref()
            .and_then(|s| s.friends.get(peer).and_then(|f| f.dht_record_key.clone()));
        // No profile record known yet: its watch, when set, reads it.
        let Some(record) = record else {
            return;
        };
        let read = rekindle_presence::read_sealed_presence(Arc::new(self.clone()), peer, &record);
        // A GET: off the receive path that stored the key.
        self.scope().spawn_or_drop("friend presence read", read);
    }

    async fn watch_participant(&self, peer: &str, record_key: &str) {
        watch::watch_participant(self, peer, record_key).await;
    }

    async fn unwatch_friend(&self, peer: &str) {
        // Releasing the friend's lease closes the record, which is what
        // ends its watch; the key-to-friend mapping is the projection's.
        watch::release_participant(self, peer).await;
        self.ctx.friend_stores.watch_retries.lock().forget(peer);
        let lease = self.ctx.friend_watches.leases.lock().remove(peer);
        let pool = self.node().ok().and_then(|node| node.records());
        if let (Some(lease), Some(pool)) = (lease, pool) {
            pool.release(lease).await;
        }
    }

    fn forget_participant_writer(&self, gate: &ParticipantGate) {
        participant::forget(self, gate.peer());
    }

    fn saved_writer_key(&self, gate: &ParticipantGate) -> Option<String> {
        participant::saved_key(self, gate.peer())
    }

    async fn keep_request_inbox(
        &self,
        record_key: &str,
        owner_keypair: &str,
        lease: LeaseId,
    ) -> Result<(), FriendError> {
        let kept = self.keep_inbox_owner(record_key, owner_keypair);
        let pool = self
            .node()?
            .require_records()
            .map_err(|e| FriendError::NotReady(format!("records: {e}")))?;
        if let Err(e) = kept {
            pool.release(lease).await;
            return Err(e);
        }
        inbox_watch::hold(self, &pool, record_key, lease).await;
        Ok(())
    }

    async fn keep_reply_inbox(
        &self,
        record_key: &str,
        owner_keypair: &str,
        lease: LeaseId,
    ) -> Result<(), FriendError> {
        let pool = self
            .node()?
            .require_records()
            .map_err(|e| FriendError::NotReady(format!("records: {e}")))?;
        if let Err(e) = self.keep_inbox_owner(record_key, owner_keypair) {
            pool.release(lease).await;
            return Err(e);
        }
        inbox_watch::hold_reply(self, &pool, record_key, lease).await;
        Ok(())
    }

    async fn keep_code_inbox(
        &self,
        record_key: &str,
        owner_keypair: &str,
        lease: LeaseId,
    ) -> Result<(), FriendError> {
        let pool = self
            .node()?
            .require_records()
            .map_err(|e| FriendError::NotReady(format!("records: {e}")))?;
        if let Err(e) = self.keep_inbox_owner(record_key, owner_keypair) {
            pool.release(lease).await;
            return Err(e);
        }
        inbox_watch::hold_code(self, &pool, record_key, lease).await;
        Ok(())
    }

    async fn drop_code_inbox(&self, record_key: &str) {
        inbox_watch::release_code(self, record_key).await;
        self.forget_inbox_owner(record_key);
    }

    async fn publish_code_inbox(&self, record_key: &str) -> Result<(), FriendError> {
        self.ctx
            .own_presence
            .write_profile(
                rekindle_types::dht_layout::profile::CODE_INBOX,
                record_key.as_bytes().to_vec(),
            )
            .await
            .map_err(FriendError::Failed)
    }

    async fn sync_reply_inboxes(&self) {
        inbox_watch::rewatch_open_requests(self).await;
    }

    fn keep_group_rendezvous(
        &self,
        group_id: &str,
        mint: &rekindle_dm::RendezvousMint,
    ) -> Result<(), FriendError> {
        rendezvous_watch::keep_writers(self, group_id, mint)
    }

    fn group_rendezvous_writers(
        &self,
        group_id: &str,
    ) -> Result<Option<rekindle_dm::RendezvousMint>, FriendError> {
        rendezvous_watch::writers(self, group_id)
    }

    fn forget_group_rendezvous(&self, group_id: &str) -> Result<(), FriendError> {
        rendezvous_watch::forget_writers(self, group_id)
    }

    async fn sync_group_rendezvous(&self) {
        rendezvous_watch::sync(self, false).await;
    }

    fn reply_inbox_owner(
        &self,
        record_key: &str,
    ) -> Result<Option<zeroize::Zeroizing<String>>, FriendError> {
        let guard = self.ctx.vault.lock();
        let vault = guard
            .as_ref()
            .ok_or_else(|| FriendError::NotReady("the vault is locked".to_string()))?;
        rekindle_vault::typed::owner_keys::load_inbox_owner(vault, record_key)
            .map(|entry| entry.map(|entry| entry.keypair))
            .map_err(|e| FriendError::Failed(format!("reply inbox owner not read: {e}")))
    }

    async fn drop_request_inbox(&self, record_key: &str) {
        inbox_watch::release(self, record_key).await;
        self.forget_inbox_owner(record_key);
    }

    async fn reseal_own_presence(&self) {
        self.ctx.own_presence.reseal().await;
    }

    async fn rotate_own_profile(&self) -> Result<String, FriendError> {
        crate::host::own_records::rotate_profile(&self.ctx)
            .await
            .map_err(FriendError::Failed)
    }

    async fn hold_backend_intent(&self, held: BackendHold) -> Result<(), FriendError> {
        let (action, cancel, kind) = match held {
            BackendHold::SessionReset { peer } => (
                IpcRequest::from(friend::ResetAccept {
                    public_key: peer.clone(),
                }),
                Some(IpcRequest::from(friend::ResetDecline { public_key: peer })),
                IntentKind::AcceptSessionReset,
            ),
            // Nothing was asked of the friend: Cancel only drops the hold
            // (ruling Q1).
            BackendHold::SessionReinitiate { peer } => (
                IpcRequest::from(friend::Reinitiate { public_key: peer }),
                None,
                IntentKind::ReinitiateSession,
            ),
            // The review is on the friend as we know them and the new key
            // it names; the commit acts on that key only (owner ruling R1,
            // finding 79 review M2).
            BackendHold::IdentityRotation { peer, new_identity } => {
                tracing::debug!(peer = %peer, new_identity = %new_identity, "identity rotation held");
                (
                    IpcRequest::from(friend::RotationAccept {
                        public_key: peer.clone(),
                        new_key: new_identity.clone(),
                    }),
                    Some(IpcRequest::from(friend::RotationDecline {
                        public_key: peer,
                        new_key: new_identity,
                    })),
                    IntentKind::AcceptIdentityRotation,
                )
            }
        };
        crate::host::backend_hold::raise(&self.ctx, action, cancel, kind, same_hold)
            .await
            .map(|_| ())
            .map_err(|refused| match refused {
                HoldRefused::Locked => FriendError::Locked,
                HoldRefused::Select(why) => FriendError::Failed(why),
                HoldRefused::Gate(why) => FriendError::Conflict(why),
            })
    }

    fn own_prekey_lease(&self) -> Option<LeaseId> {
        *self.ctx.own_prekey_lease.lock()
    }

    fn scope(&self) -> Arc<rekindle_lifecycle::SessionScope> {
        self.ctx.unlock_scope_or_closed()
    }

    fn clock(&self) -> &dyn rekindle_utils::Clock {
        self.ctx.clock.as_ref()
    }

    fn stamp(&self, scope: &TimeScope) -> HybridTime {
        self.ctx.clock.stamp(scope)
    }

    fn begin_epoch(&self, scope: &TimeScope) -> (Epoch, HybridTime) {
        let begun = self.ctx.clock.begin_epoch(scope);
        (begun.epoch, begun.time)
    }

    fn place(&self, scope: &TimeScope, received: ReceivedTime) -> HybridTime {
        self.ctx.clock.observe(scope, received).time()
    }

    fn rng(&self) -> &dyn rekindle_utils::RandomSource {
        self.ctx.rng.as_ref()
    }
}

/// Drop the backend hold on `peer`'s reset request: a direct
/// `SessionResetAccept` or `SessionResetDecline` answered it, so the held
/// review would act on a request that is gone (plan audit D-4).
pub(crate) fn release_reset_hold(ctx: &DaemonContext, peer: &str) {
    let Ok(identity) = ctx.require_owner() else {
        return;
    };
    let action = IpcRequest::from(friend::ResetAccept {
        public_key: peer.to_string(),
    });
    ctx.intents.retain_held(|held_by, held_action| {
        !(held_by.conn.is_none() && held_by.identity == identity && same_hold(held_action, &action))
    });
}

/// Whether `a` and `b` are the same backend hold: the same kind for the
/// same friend.
fn same_hold(a: &IpcRequest, b: &IpcRequest) -> bool {
    match (a, b) {
        (
            IpcRequest::Friend(FriendRequest::ResetAccept(friend::ResetAccept { public_key: x })),
            IpcRequest::Friend(FriendRequest::ResetAccept(friend::ResetAccept { public_key: y })),
        )
        | (
            IpcRequest::Friend(FriendRequest::RotationAccept(friend::RotationAccept {
                public_key: x,
                ..
            })),
            IpcRequest::Friend(FriendRequest::RotationAccept(friend::RotationAccept {
                public_key: y,
                ..
            })),
        )
        | (
            IpcRequest::Friend(FriendRequest::Reinitiate(friend::Reinitiate { public_key: x })),
            IpcRequest::Friend(FriendRequest::Reinitiate(friend::Reinitiate { public_key: y })),
        ) => x == y,
        _ => false,
    }
}
