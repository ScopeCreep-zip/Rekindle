//! What the friend and 1:1 operations need from the Host (plan E2.1). The
//! transport sits below `rekindle-node`, so everything the Host owns comes
//! through this one trait, which the Host implements once for both hosts
//! (`rekindle_node::host::adapters::friends`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use parking_lot::{Mutex, RwLock};
use rekindle_events::typing::{TypingExpiry, TypingSessions};
use rekindle_types::epoch::Epoch;
use rekindle_types::friend_store::FriendStore;
use rekindle_types::hybrid_time::{HybridTime, ReceivedTime, TimeScope};
use rekindle_types::subscription_events::SubscriptionEvent;
use zeroize::Zeroizing;

use super::error::FriendError;
use super::session_reset::IncomingReset;
use crate::broadcast::node::TransportNode;
use crate::operations::direct::replay::ReplayGuard;
use crate::session::Session;

/// An action the backend holds for the user's review (plan E2.1): the Host
/// turns it into its gate's held action and the one sent on Cancel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendHold {
    /// A friend asked to reset our secure session: commit accepts it,
    /// Cancel declines it.
    SessionReset { peer: String },
    /// A friend rotated their identity to `new_identity` (hex): commit
    /// moves them to it, Cancel drops the rotation (owner ruling R1).
    IdentityRotation { peer: String, new_identity: String },
    /// Our retry requests to a friend are exhausted (plan E2.5 last stage,
    /// ruling Q1): commit re-initiates the session with the user-started
    /// reset, Cancel only drops the hold. Nothing re-initiates without it.
    SessionReinitiate { peer: String },
}

/// A co-creator's answer: its verified `(pseudonym, signature)`, or
/// `None` for a decline (plan E3.2 S7s.3).
pub type CreatorAnswer = Option<([u8; 32], [u8; 64])>;

/// The 1:1 receive and handshake state the Host keeps for the unlocked
/// identity, cleared at lock.
#[derive(Default)]
pub struct FriendStores {
    /// Bounded work submitted by the direct ring carriers.
    pub(crate) ring_ingress: crate::operations::direct::rings::RingIngressQueue,
    /// Serializes local group-DM membership and key changes.
    pub group_membership_gate: tokio::sync::Mutex<()>,
    /// The co-creators' answers to our reserved creations (plan E3.2
    /// S7s.3), by anchor then co-creator: `Some((pseudonym, signature))`
    /// for a verified accept, `None` for a decline. Memory only, like the
    /// anchor's one-time key the round finishes with (ADR 0011).
    pub creator_answers: Mutex<HashMap<String, HashMap<String, CreatorAnswer>>>,
    /// Pre-session frames already accepted, so a replayed copy is dropped.
    pub replay: Mutex<ReplayGuard>,
    /// Each friend's pending reset request, until the user answers it (one
    /// per friend, the newest wins).
    pub incoming_resets: Mutex<HashMap<String, IncomingReset>>,
    /// Our first contacts not yet answered under their session, by peer
    /// (plan E2.4, B6).
    pub first_contacts: Mutex<HashMap<String, crate::operations::prekeys::FirstContact>>,
    /// The peers to whom a first contact's row (the PreKeyInit carrying our
    /// `FriendAccept` or `SessionResetAccept`) may still be unsettled in the
    /// outbox (plan HOL1): set when it is committed or retried, rebuilt from
    /// the outbox at unlock, cleared when the peer's frame under the session
    /// settles it. A peer not here costs a received frame no outbox query.
    pub unsettled_first_contacts: Mutex<HashSet<String>>,
    /// Our group control frames that opened a session with a roster member
    /// from their prekey record, until they answer under it (plan E2.6,
    /// B6): the frame resent once from a fresh slot if they refuse it.
    pub group_first_contacts:
        Mutex<HashMap<String, crate::operations::group_dm::GroupFirstContact>>,
    /// Each friend's verified identity rotation awaiting the user's
    /// review, by their current key: the new identity (owner ruling R1).
    /// Memory only; the friend re-sends it on their next contact.
    pub pending_rotations: Mutex<HashMap<String, [u8; 32]>>,
    /// Who is typing to us, and when each start lapses (plan E2.3).
    pub typing_in: Mutex<TypingExpiry>,
    /// Our typing sessions, one per conversation (plan E2.3).
    pub typing_out: Mutex<TypingSessions>,
    /// Delivery receipts waiting for their coalescing delay, or held while
    /// we are Invisible (plan E2.5).
    pub acks: Mutex<crate::operations::dm::ack::PendingAcks>,
    /// Per peer, the read position we sent and the highest seq of its
    /// published route seen, to send that position again into a newer
    /// route (plan E2.5, `dm::read_replay`).
    pub read_replay: Mutex<crate::operations::dm::read_replay::ReadReplay>,
    /// The DM chain diffs in flight, one per peer (plan E2.5, D23).
    pub streams: rekindle_sync::stream::StreamEngine,
    /// One gate per peer around our participant record's check-and-create
    /// (plan E2.5, MSR): one creator, the others await its record.
    pub participant_gates: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Serializes code inbox replacement with its current-slot check and
    /// with token rotation.
    pub(super) code_inbox_gate: tokio::sync::Mutex<()>,
    /// The watch opens that failed, retried on the maintenance tick until
    /// they open (plan E2.6).
    pub watch_retries: Mutex<super::watch_retry::WatchRetries>,
    /// Messages from peers we asked, held until their accept lands (plan
    /// E2.5i R2-2); their `unprocessed` rows outlive a lock.
    pub held: Mutex<crate::operations::direct::held::HeldMessages>,
    /// Wakes the Host's disappearing-message expiry task (plan E7.1): a
    /// new `expire_at` may be the earliest.
    pub expiry: tokio::sync::Notify,
    /// How this unlock's own-records stage ended (plan E2.5 FC1): what an
    /// operation naming our profile and mailbox (a friend code, an invite,
    /// a request, a first message) waits on instead of a timer. A watch
    /// per waiter, woken in the order they subscribed (RK1): each woken
    /// operation draws ids and sends.
    pub own_records: OwnRecordsWatch,
}

/// [`FriendStores::own_records`]: the stage, a watch per waiter (RK1).
pub type OwnRecordsWatch = Arc<rekindle_route::ordered_watch::OrderedWatch<OwnRecordsStage>>;

/// The own-records stage's outcome for the unlocked identity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OwnRecordsStage {
    /// Still writing (or not started): our profile and mailbox may not be
    /// named yet.
    #[default]
    Pending,
    /// Our profile and mailbox are held and in the session projection.
    Held,
    /// The stage ended without them: why.
    Failed(String),
}

impl OwnRecordsStage {
    /// The stage as a frontend shows it (plan E2.5 FC3): its phase and,
    /// when it failed, why.
    #[must_use]
    pub fn phase(
        &self,
    ) -> (
        rekindle_types::subscription_events::OwnRecordsPhase,
        Option<String>,
    ) {
        use rekindle_types::subscription_events::OwnRecordsPhase;
        match self {
            Self::Pending => (OwnRecordsPhase::Pending, None),
            Self::Held => (OwnRecordsPhase::Held, None),
            Self::Failed(why) => (OwnRecordsPhase::Failed, Some(why.clone())),
        }
    }

    /// The stage as every frontend is told it (plan E2.5 FC3).
    #[must_use]
    pub fn event(&self) -> rekindle_types::subscription_events::NetworkEvent {
        let (phase, error) = self.phase();
        rekindle_types::subscription_events::NetworkEvent::OwnRecordsChanged { phase, error }
    }
}

impl FriendStores {
    /// Forget everything (lock).
    pub fn clear(&self) {
        self.replay.lock().clear();
        self.creator_answers.lock().clear();
        self.incoming_resets.lock().clear();
        self.first_contacts.lock().clear();
        self.unsettled_first_contacts.lock().clear();
        self.group_first_contacts.lock().clear();
        self.pending_rotations.lock().clear();
        self.typing_in.lock().clear();
        self.typing_out.lock().clear();
        self.acks.lock().clear();
        self.read_replay.lock().clear();
        self.participant_gates.lock().clear();
        self.watch_retries.lock().clear();
        self.held.lock().clear();
        self.own_records.send_replace(OwnRecordsStage::Pending);
    }

    /// The gate around our participant record for `peer`; held only
    /// through [`super::ParticipantGate::lock`], the one way to hold it.
    #[must_use]
    pub(super) fn participant_gate(&self, peer: &str) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(
            self.participant_gates
                .lock()
                .entry(peer.to_string())
                .or_default(),
        )
    }
}

/// The Host, as the friend and 1:1 operations see it.
#[async_trait::async_trait]
pub trait FriendHost: Send + Sync {
    /// Apply an authenticated ring or a control for a call the Host owns.
    async fn on_group_ring(
        &self,
        opened: &crate::operations::direct::Opened,
        received_at: i64,
    ) -> crate::operations::direct::rings::Disposition;

    /// Revoke pending ring acknowledgement dispatches when a friendship closes.
    fn revoke_ring_acks(&self, peer: &str);

    /// An owned handle to this Host, for work that outlives the call (a
    /// background send in the unlock scope).
    fn owned(&self) -> Arc<dyn FriendHost>;
    /// The unlocked identity's database.
    ///
    /// # Errors
    /// `Locked` while no identity is unlocked.
    fn db(&self) -> Result<rekindle_db::Db, FriendError>;
    /// The session projection (`HostStores.session`).
    fn session(&self) -> &Arc<RwLock<Option<Session>>>;
    /// Our side of a ratchet step: the unlocked identity, the Host's
    /// generator and its clock now (plan E2.3, `rekindle_db::ratchet`).
    ///
    /// # Errors
    /// `Locked` while no identity is unlocked.
    fn local_party(&self) -> Result<rekindle_db::ratchet::LocalParty, FriendError>;
    /// The Ed25519 identity secret.
    ///
    /// # Errors
    /// `Locked` while no identity is unlocked.
    fn identity_secret(&self) -> Result<Zeroizing<[u8; 32]>, FriendError>;
    /// The transport node: its ports, records and peer route cache.
    ///
    /// # Errors
    /// `NotReady` before the node is up.
    fn node(&self) -> Result<Arc<TransportNode>, FriendError>;
    /// The receive gate's friendship authority over the identity's
    /// database.
    ///
    /// # Errors
    /// `Locked` while no identity is unlocked.
    fn friend_store(&self) -> Result<Arc<dyn FriendStore>, FriendError>;
    /// The 1:1 receive and handshake state.
    fn stores(&self) -> &FriendStores;
    /// The unlocked identity's outbox (plan E2.5, D22).
    ///
    /// # Errors
    /// `Locked` while no identity is unlocked.
    fn outbox(&self) -> Result<Arc<dyn crate::operations::dm::outbox::DmOutbox>, FriendError>;
    /// Our dm participant record for the conversation `gate` holds and
    /// its owner keypair (plan E2.5, MSR), created when none is stored and
    /// the conversation takes one: the keypair is saved to the vault before
    /// the record key is stored. The gate is the caller's, held across the
    /// check and the creation (defect 53, I3).
    async fn participant_writer(
        &self,
        gate: &super::ParticipantGate,
    ) -> Result<crate::operations::dm::stream::ParticipantWriter, FriendError>;
    /// Our stored participant record for `peer` and its saved writer, when
    /// both are held; never creates one.
    async fn held_participant_writer(
        &self,
        peer: &str,
    ) -> Result<Option<crate::operations::dm::stream::ParticipantWriter>, FriendError>;
    /// The group-DM owner's Host side over the unlocked identity (plan
    /// E2.6): its groups, keys and held invites, identity signature and
    /// event journal.
    ///
    /// # Errors
    /// `Locked` while no identity is unlocked.
    fn group_dm(&self) -> Result<Arc<dyn rekindle_dm::GroupDmDeps>, FriendError>;
    /// Our group chain for the group `gate` holds (32 hex) and its owner keypair
    /// (plan E2.6), made single-flight when none is saved; the keypair is
    /// in the vault before the key is returned. With `of_held_group`, one
    /// is made only for a group we hold, read under the chain's gate, so
    /// nothing is made for a group left meanwhile (defect 53); a group
    /// being created or accepted is not stored yet and passes `false`.
    async fn group_chain_writer(
        &self,
        gate: &super::ParticipantGate,
        of_held_group: bool,
    ) -> Result<crate::operations::dm::stream::ParticipantWriter, FriendError>;
    /// Keep the eight writers of `group_id`'s (32 hex) rendezvous record we
    /// minted (plan decision 67 item 3) in the vault.
    ///
    /// # Errors
    /// The vault is locked or its write failed.
    fn keep_group_rendezvous(
        &self,
        group_id: &str,
        mint: &rekindle_dm::RendezvousMint,
    ) -> Result<(), FriendError>;
    /// The writers of `group_id`'s rendezvous record, when we minted it.
    ///
    /// # Errors
    /// The vault is locked or its read failed.
    fn group_rendezvous_writers(
        &self,
        group_id: &str,
    ) -> Result<Option<rekindle_dm::RendezvousMint>, FriendError>;
    /// Forget the writers of `group_id`'s rendezvous record (we left the
    /// group, so its creator holds them no longer; plan decision 67 item 3).
    ///
    /// # Errors
    /// The vault is locked or its delete failed.
    fn forget_group_rendezvous(&self, group_id: &str) -> Result<(), FriendError>;
    /// Hold and watch exactly our column of every group's rendezvous record
    /// we hold a place in (`repo::group_dm_rendezvous`, plan decision 67
    /// item 3): one not held is opened and watched (an accept, a create),
    /// and one whose group is gone (a leave) is released.
    async fn sync_group_rendezvous(&self);
    /// Our saved group chain for `group_id` (32 hex) and its writer, when
    /// held; never creates one (the retire tick, plan E2.6).
    async fn held_group_chain_writer(
        &self,
        group_id: &str,
    ) -> Result<Option<crate::operations::dm::stream::ParticipantWriter>, FriendError>;
    /// Apply an accepted friend's creator-set frame (plan E3.2 S7s.3):
    /// a co-creator invite is held for the user's answer, an answer goes to
    /// our pending creation, a withdrawal closes the held invite, a join
    /// link joins. Whether it was handled (false keeps it for the replay).
    async fn on_creator_round(
        &self,
        sender: &str,
        frame: super::creator_round::CreatorFrame,
    ) -> bool;
    /// Whether our own status is Invisible (receipts are held meanwhile).
    fn invisible(&self) -> bool;
    /// Journal an event for every frontend (D21).
    fn publish(&self, event: SubscriptionEvent);
    /// Append to the identity's audit chain.
    async fn audit(&self, kind: rekindle_audit::AuditKind, detail: serde_json::Value);
    /// Watch a friend's profile record for their presence.
    async fn watch_friend(&self, peer: &str, profile_dht_key: &str);
    /// Read `peer`'s STATUS and GAME_INFO once more: their presence key was
    /// just stored, so a value dropped for want of it opens now (plan E2.5).
    async fn read_friend_presence(&self, peer: &str);
    /// Watch the participant record `record_key` that `peer`'s chain to us
    /// is on (plan E2.5): a record replacing the one held re-watches.
    async fn watch_participant(&self, peer: &str, record_key: &str);
    /// Stop watching a friend's profile record (removal, block, rotation).
    /// Our chain record's writer stays: see
    /// [`FriendHost::forget_participant_writer`].
    async fn unwatch_friend(&self, peer: &str);
    /// Forget our chain record's writer for `conversation` (decision 67
    /// item 2), a peer's key or a group's id: the request, friendship or
    /// group ended (cancel, expiry, removal, block, their removal of us, an
    /// identity rotation's old key, a leave). The pool's re-sends of that
    /// record are cancelled with it. After it no record is made for a peer
    /// until a new request or accept. Called with the conversation's
    /// [`super::ParticipantGate`] held (`gate`) and the conversation
    /// ended: by an ending under that gate, or through
    /// [`super::forget_ended`].
    fn forget_participant_writer(&self, gate: &super::ParticipantGate);
    /// The record key of the writer saved for the gate's conversation (a
    /// peer's dm chain or a group's), whatever its friendship or group
    /// row says: what [`super::forget_ended`] checks the conversation
    /// against (#113 invariant I4). `None` when none is saved or the vault
    /// is locked.
    fn saved_writer_key(&self, gate: &super::ParticipantGate) -> Option<String>;
    /// Hold an invite's request inbox (plan E2.5, D17): keep its owner
    /// keypair in the vault, and watch its writer's subkey on `lease`.
    async fn keep_request_inbox(
        &self,
        record_key: &str,
        owner_keypair: &str,
        lease: rekindle_records::lease::LeaseId,
    ) -> Result<(), FriendError>;
    /// Drop an invite's request inbox: stop watching it, release it and
    /// forget its owner keypair.
    async fn drop_request_inbox(&self, record_key: &str);
    /// Hold our friend code's request inbox (plan RV2e): keep its owner
    /// keypair in the vault, and watch its writer's subkey on `lease`; what
    /// lands there is opened by `inbox::received_reply` and the slot rolled
    /// (`code_inbox::landed`).
    async fn keep_code_inbox(
        &self,
        record_key: &str,
        owner_keypair: &str,
        lease: rekindle_records::lease::LeaseId,
    ) -> Result<(), FriendError>;
    /// Drop a friend code's request inbox: stop watching it, release it and
    /// forget its owner keypair.
    async fn drop_code_inbox(&self, record_key: &str);
    /// Publish our code's current request inbox in our profile's
    /// `CODE_INBOX` subkey (plan RV2e).
    ///
    /// # Errors
    /// The write failed.
    async fn publish_code_inbox(&self, record_key: &str) -> Result<(), FriendError>;
    /// Hold our request's reply inbox (plan RV2): keep its owner keypair in
    /// the vault, and watch its writer's subkey on `lease`; what lands there
    /// is opened by `inbox::received_reply`.
    async fn keep_reply_inbox(
        &self,
        record_key: &str,
        owner_keypair: &str,
        lease: rekindle_records::lease::LeaseId,
    ) -> Result<(), FriendError>;
    /// Hold and watch exactly the reply inboxes of our open requests
    /// (`repo::friends::reply_inboxes`): one not held is reopened (an
    /// unlock), and one whose request settled (accepted, cancelled,
    /// expired) is released and its owner keypair forgotten.
    async fn sync_reply_inboxes(&self);
    /// The owner keypair of our reply inbox `record_key`, kept in the vault
    /// by [`Self::keep_reply_inbox`] (plan RV2): the writer of its owner
    /// subkey's one write, which puts it on the network before our request
    /// is sent (`inbox::reply_slot`).
    ///
    /// # Errors
    /// The vault is locked or could not be read.
    fn reply_inbox_owner(&self, record_key: &str)
        -> Result<Option<Zeroizing<String>>, FriendError>;
    /// Move our profile to a new record under a fresh owner key (block),
    /// as the Host's own-records stage writes one; the new record's key.
    ///
    /// # Errors
    /// The new record could not be created or stored.
    async fn rotate_own_profile(&self) -> Result<String, FriendError>;
    /// Rewrite our STATUS and GAME_INFO under the session's current
    /// friend-presence key (after a rotation, plan E2.5).
    async fn reseal_own_presence(&self);
    /// Hold `held` for the user's review.
    ///
    /// # Errors
    /// The gate refused it (too many held for this identity).
    async fn hold_backend_intent(&self, held: BackendHold) -> Result<(), FriendError>;
    /// Our prekey record's writable lease, once the unlock's own-records
    /// stage opened or created it (plan E2.4).
    fn own_prekey_lease(&self) -> Option<rekindle_records::lease::LeaseId>;
    /// The unlock's scope: background sends run in it.
    fn scope(&self) -> Arc<rekindle_lifecycle::SessionScope>;
    /// The Host's clock (C9.2), for deadlines and ages. What a conversation is
    /// ordered by comes from [`Self::stamp`] and [`Self::place`].
    fn clock(&self) -> &dyn rekindle_utils::Clock;
    /// The time of something written now in the conversation `scope`, from the
    /// node's time authority.
    fn stamp(&self, scope: &TimeScope) -> HybridTime;
    /// Begin the next epoch of `scope`, from the node's time authority, and the
    /// time it begins at. Both are stored (`time_floors::begin_epoch`) in the
    /// transaction of what the epoch begins.
    fn begin_epoch(&self, scope: &TimeScope) -> (Epoch, HybridTime);
    /// Where something `received` from a verified member of `scope` goes in
    /// its order.
    fn place(&self, scope: &TimeScope, received: ReceivedTime) -> HybridTime;
    /// The Host's id and nonce source (C9.2); never an AEAD nonce.
    fn rng(&self) -> &dyn rekindle_utils::RandomSource;
    /// Whether `peer` is a friend or a peer with an open handshake (our
    /// request pending, or theirs waiting for our answer): only such a
    /// peer's evidence rotates our General route (plan RV2). Locked, or a
    /// read that failed, is `false`: unattributed evidence never counts.
    async fn open_handshake_or_friend(&self, peer: &str) -> bool {
        let owner = self
            .session()
            .read()
            .as_ref()
            .map(|s| s.identity.public_key_hex.clone());
        let (Some(owner), Ok(db)) = (owner, self.db()) else {
            return false;
        };
        let peer = peer.to_owned();
        match db
            .call(move |conn| {
                rekindle_db::repo::friends::open_handshake_or_friend(conn, &owner, &peer)
            })
            .await
        {
            Ok(open) => open,
            Err(e) => {
                tracing::warn!(error = %e, "friendship read failed: evidence not counted");
                false
            }
        }
    }
}
