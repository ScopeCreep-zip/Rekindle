//! The own-records stage (plan E1.1): the unlocked identity's mailbox,
//! prekey record (plan E2.4, `super::own_prekeys`), profile, friend list
//! and account, on the record port, on both hosts. Opened when the identity has them, created when it does
//! not (a new identity), so create needs no transport of its own.
//!
//! Every record with an owner keypair of its own is held by one rule
//! (`super::owned_record`): saved vault entry first, compared with the
//! identity row at unlock and repaired from the vault after an interrupted
//! write. The keys land in the session projection, and the current general
//! route is published to the profile and the mailbox; a route that lands
//! later is the transport's route publisher's. Our prekey record is
//! reconciled and filled before the profile names it, and only then is the
//! prekey maintenance told it may start (`prekeys_ready`).

use std::sync::Arc;

use parking_lot::RwLock;
use rekindle_db::repo::identity::OwnedRecord;
use rekindle_db::DbHandle;
use rekindle_protocol::dht::{account, friends, profile};
use rekindle_records::lease::LeaseId;
use rekindle_records::port::{RecordPort, RouteClass};
use rekindle_transport::operations::friend::OwnRecordsStage;
use rekindle_transport::{Session, TransportNode};
use rekindle_vault::VaultHandle;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::owned_record::{Held, Owner, StoredRecord};
use super::shell_hooks::{OwnRecordKeys, ShellHooks};

mod publication;

/// What the stage needs, owned so it runs in the unlock scope.
pub(crate) struct OwnRecords {
    pub transport: Arc<TransportNode>,
    pub db: Arc<DbHandle>,
    pub vault: VaultHandle,
    pub session: Arc<RwLock<Option<Session>>>,
    /// Where the stage's outcome is told (plan E2.5 FC1): the friend
    /// operations naming our profile and mailbox wait on it.
    pub outcome: rekindle_transport::operations::friend::OwnRecordsWatch,
    /// Told the moment the projection names our profile and mailbox: those
    /// operations wake on it, before the stage's account and landed steps.
    pub named: rekindle_transport::operations::friend::OwnNamedWatch,
    pub shell: Option<Arc<dyn ShellHooks>>,
    /// The Host's generator (C9.2): this device's id is minted with it
    /// (the prekeys are the prekey maintenance's, plan E2.4).
    pub rng: Arc<dyn rekindle_utils::RandomSource>,
    /// Our presence: its message goes into the profile, and its publisher
    /// writes our status once the profile exists.
    pub presence: super::own_presence::OwnPresence,
    /// Where the profile's session lease is kept, so a rotation (block)
    /// can release it (`DaemonContext.own_profile_lease`).
    pub profile_lease: Arc<parking_lot::Mutex<Option<LeaseId>>>,
    /// Where our prekey record's session lease is kept
    /// (`DaemonContext.own_prekey_lease`): the prekey maintenance and the
    /// refills write through it.
    pub prekey_lease: Arc<parking_lot::Mutex<Option<LeaseId>>>,
    /// The one writer at a time of our prekey record
    /// (`DaemonContext.own_prekey_writes`): the stage holds it from its
    /// reconcile through its later slots.
    pub prekey_writes: Arc<tokio::sync::Mutex<()>>,
    /// Sent once our prekey record is held, reconciled and filled: the
    /// prekey maintenance waits for it (audit D-7), so it never mints
    /// beside the stage. Dropped unsent when the record is not held.
    pub prekeys_ready: Option<tokio::sync::oneshot::Sender<()>>,
    /// The friend operations' Host: the stage reconciles our prekey record
    /// and publishes its first set through it before the profile names it.
    pub friends: super::adapters::friends::HostFriends,
    pub public_key: String,
    pub secret: Zeroizing<[u8; 32]>,
}

/// Tell every frontend where the own-records stage is (plan E2.5 FC3):
/// its state now, then each change (`Held`, `Failed`, or `Pending` again
/// at a lock), until `stop` (the unlock ends). The windows awaiting an
/// invite, a friend request or a first message show the wait from it.
pub(crate) async fn tell_stage(
    mut stage: tokio::sync::watch::Receiver<OwnRecordsStage>,
    friends: super::adapters::friends::HostFriends,
    stop: CancellationToken,
) {
    use rekindle_transport::operations::friend::FriendHost;
    loop {
        let event = stage.borrow_and_update().event();
        friends.publish(rekindle_types::subscription_events::SubscriptionEvent::Network(event));
        let changed = stop.run_until_cancelled(stage.changed()).await;
        if !matches!(changed, Some(Ok(()))) {
            return;
        }
    }
}

/// Issue our live friend code's slot once our profile is held (plan RV2e),
/// attempted again while the network misses it.
async fn issue_code_slot(friends: &super::adapters::friends::HostFriends) {
    loop {
        match rekindle_transport::operations::friend::code_inbox::issue(friends).await {
            Ok(()) => return,
            Err(e) => tracing::warn!(error = %e, "friend code slot not issued — attempted again"),
        }
        tokio::time::sleep(super::adapters::friends::CODE_SLOT_RETRY).await;
    }
}

/// The records' keys as the identity row and the vault hold them.
pub(super) struct Stored {
    profile: StoredRecord,
    friend_list: StoredRecord,
    account: StoredRecord,
    mailbox: Option<String>,
    pub(super) prekeys: StoredRecord,
    pub(super) device_id: Option<String>,
}

impl OwnRecords {
    /// Run the stage until it is done or `stop` (the unlock ends), and
    /// tell its outcome; a stage cut short by the lock tells none (the
    /// lock resets it, `FriendStores::clear`).
    pub(crate) async fn run(self, stop: CancellationToken) {
        let outcome = self.outcome.clone();
        let friends = self.friends.clone();
        match self.hold(stop.clone()).await {
            Some(Ok(())) => {
                outcome.send_replace(OwnRecordsStage::Held);
                stop.run_until_cancelled(issue_code_slot(&friends)).await;
            }
            Some(Err(why)) => outcome.send_replace(OwnRecordsStage::Failed(why)),
            None => {}
        }
    }

    /// The stage: `None` when `stop` fired first, else whether our
    /// profile and mailbox are held.
    async fn hold(mut self, stop: CancellationToken) -> Option<Result<(), String>> {
        let started = tokio::time::Instant::now();
        // Readiness is the record port's own gate; the general route is
        // wanted from node-ready (C7.9b), so it is usually here already.
        let routes = self.transport.routes();
        let route = || routes.available_own(RouteClass::General);
        let Ok(pool) = self.transport.require_records() else {
            tracing::warn!("own records: no record pool");
            return Some(Err("no record pool".into()));
        };
        let stored = match self.stored().await {
            Ok(stored) => stored,
            Err(e) => {
                tracing::error!(error = %e, "own records: the stored keys could not be read");
                return Some(Err(format!("the stored keys could not be read: {e}")));
            }
        };
        let identity = rekindle_crypto::Identity::from_secret_bytes(&self.secret);
        let identity_keypair = rekindle_crypto::keypair_text::keypair_text(
            &identity.public_key_bytes(),
            identity.secret_key_bytes(),
        );
        // The name as it stands when the records are written; a rename
        // while they are is published once the profile is projected.
        let display_name = self.display_name()?;
        let name = display_name.as_str();
        let mut keys = OwnRecordKeys::default();
        let mut owners = (
            stored.profile.matching_keypair().cloned(),
            stored.friend_list.matching_keypair().cloned(),
        );

        // The prekey maintenance may start once our record is held,
        // reconciled and filled (or not held, and the sender goes unsent).
        let ready = self.prekeys_ready.take();
        let this = &self;
        let pool = pool.as_ref();
        // The published identity fields and first-contact keys do not
        // depend on route allocation. Route-bearing writes on new records
        // follow them under the network concurrency ceiling.
        let profile = async {
            let prekeys = async {
                let held = this.prekeys(pool, &stored).await;
                tracing::debug!(elapsed = ?started.elapsed(), "initial prekeys prepared");
                if let Some(ready) = ready {
                    if this.prekey_lease.lock().is_some() {
                        let _ = ready.send(());
                    }
                }
                held
            };
            tokio::join!(prekeys, this.profile(pool, &stored, name))
        };
        let mailbox = async {
            let key = this
                .hold_mailbox(pool, stored.mailbox.clone(), &identity_keypair)
                .await;
            tracing::debug!(elapsed = ?started.elapsed(), "own records: general route wait started");
            let route_blob = route().await;
            tracing::debug!(elapsed = ?started.elapsed(), "own records: general route wait ended");
            // An existing mailbox already has readers. A fresh mailbox's
            // route can wait for the initial contact records to land.
            let landed = match (&key, &stored.mailbox) {
                (Some(key), Some(_)) => {
                    Some(this.publish_mailbox_route(pool, key, &route_blob).await)
                }
                _ => None,
            };
            (key, route_blob, landed)
        };
        tracing::debug!(elapsed = ?started.elapsed(), step = "hold", "own records step started");
        let joined = stop
            .run_until_cancelled(async {
                tokio::join!(profile, this.friend_list(pool, &stored), mailbox)
            })
            .await;
        let (
            ((device_list, later, writes), profile),
            friend_list,
            (mailbox, route_blob, mailbox_landed),
        ) = joined?;
        let profile_landed = profile.as_ref().and_then(|(_, landed)| *landed);
        keys.mailbox = mailbox;
        if let Some((record, _)) = profile {
            keys.profile = Some(record.key);
            owners.0 = Some(record.keypair);
        }
        if let Some((key, owner)) = friend_list {
            keys.friend_list = Some(key);
            owners.1 = Some(owner);
        }
        let held = keys.profile.is_some() && keys.mailbox.is_some();
        tracing::debug!(elapsed = ?started.elapsed(), step = "project", "own records step started");
        self.project_contact_keys(&keys, owners);
        tracing::debug!(elapsed = ?started.elapsed(), "contact record keys projected");
        tracing::debug!(elapsed = ?started.elapsed(), step = "publication", "own records step started");
        stop.run_until_cancelled(self.finish_contact_publication(
            pool,
            &keys,
            &route_blob,
            &device_list,
            profile_landed,
            mailbox_landed,
        ))
        .await?;
        let projected = match (&keys.mailbox, self.session.write().as_mut()) {
            (Some(key), Some(session)) => {
                session.identity.mailbox_dht_key.clone_from(key);
                true
            }
            _ => false,
        };
        // Not after a lock, which cleared the session and the watch.
        if held && projected {
            self.named.send_replace(true);
        }
        // The account has no remote readers. Complete it before starting
        // the remaining prekey slots.
        tracing::debug!(elapsed = ?started.elapsed(), step = "account", "own records step started");
        stop.run_until_cancelled(self.account(pool, &stored, name))
            .await?;
        tracing::debug!(elapsed = ?started.elapsed(), step = "publish later", "own records step started");
        self.publish_later(later, writes);
        // The status, now that the projection names the profile (a created
        // identity had none until this stage).
        self.presence.republish();
        self.publish_renamed(&display_name).await;
        if let Some(shell) = &self.shell {
            shell.own_records(&keys);
        }
        if !held {
            tracing::warn!("own records: the profile or the mailbox was not published");
            return Some(Err("the profile or the mailbox could not be written".into()));
        }
        // Held means on the network: a write that missed is held by the
        // pool until it lands (FC3's wait stays up until then).
        let records: Vec<String> = [keys.profile, keys.friend_list, keys.mailbox]
            .into_iter()
            .flatten()
            .chain(
                self.prekey_lease
                    .lock()
                    .and_then(|lease| pool.key_of(lease)),
            )
            .collect();
        tracing::debug!(elapsed = ?started.elapsed(), step = "landed", "own records step started");
        stop.run_until_cancelled(super::own_records_landed::landed(pool, &records))
            .await?;
        tracing::info!("own records held");
        Some(Ok(()))
    }

    async fn stored(&self) -> Result<Stored, String> {
        let db = self.db.current().map_err(|e| e.to_string())?;
        let owner = self.public_key.clone();
        let columns = db
            .call(move |conn| {
                Ok(rekindle_db::repo::identity::login_row(conn, &owner)?.map(|(_, c)| c))
            })
            .await
            .map_err(|e| e.to_string())?;
        let columns = columns.ok_or("the identity database has no identity row")?;
        let guard = self.vault.lock();
        let vault = guard.as_ref().ok_or("the vault is locked")?;
        Ok(Stored {
            profile: StoredRecord::load(vault, OwnedRecord::Profile, columns.profile)?,
            friend_list: StoredRecord::load(vault, OwnedRecord::FriendList, columns.friend_list)?,
            account: StoredRecord::load(vault, OwnedRecord::Account, columns.account)?,
            mailbox: columns.mailbox,
            prekeys: StoredRecord::load(vault, OwnedRecord::Prekeys, columns.prekeys)?,
            device_id: columns.device_id,
        })
    }

    /// The owned-record rule's view of this identity.
    pub(super) fn owner(&self) -> Owner<'_> {
        Owner {
            vault: &self.vault,
            db: &self.db,
            public_key: &self.public_key,
        }
    }

    async fn profile(
        &self,
        pool: &dyn RecordPort,
        stored: &Stored,
        display_name: &str,
    ) -> Option<(Held, Option<bool>)> {
        let status_message = self.presence.view().status_message;
        let fields = profile::ProfileFields {
            display_name,
            status_message: &status_message,
            prekey_records: None,
            route_blob: &[],
        };
        // An existing profile is re-opened, never replaced: its key is
        // random per create (V4) and peers hold it.
        let held = self
            .owner()
            .hold(
                pool,
                OwnedRecord::Profile,
                &stored.profile,
                |key, owner| async move { profile::open_profile(pool, &key, &owner).await },
                || async move {
                    let (lease, key, owner) = pool
                        .create(&rekindle_records::schema::profile(), None)
                        .await?;
                    let outcome = profile::set_own_profile_subkey(
                        pool,
                        &key,
                        profile::SUBKEY_DISPLAY_NAME,
                        display_name.as_bytes().to_vec(),
                    )
                    .await?;
                    super::own_records_landed::missed(&self.transport, &outcome, "new profile");
                    Ok((lease, key, owner))
                },
            )
            .await?;
        *self.profile_lease.lock() = Some(held.lease);
        let route_landed = if held.created {
            None
        } else {
            let route_blob = self
                .transport
                .routes()
                .available_own(RouteClass::General)
                .await;
            let fields = profile::ProfileFields {
                route_blob: &route_blob,
                ..fields
            };
            let publication = profile::publish_profile_fields(pool, &held.key, fields).await;
            match publication.fields {
                Ok(outcome) => {
                    super::own_records_landed::missed(&self.transport, &outcome, "profile fields");
                }
                Err(e) => tracing::warn!(error = %e, "own records: profile fields not written"),
            }
            Some(publication.route_landed)
        };
        Some((held, route_landed))
    }

    /// Name our prekey record in the profile (subkey 5), now that it holds
    /// its first-contact keys; nothing when it could not be held.
    async fn device_list(&self, pool: &dyn RecordPort, profile_key: &str, list: &[u8]) {
        if list.is_empty() {
            return;
        }
        let ready = super::own_records_landed::write_started(&self.transport, "device list");
        let written = profile::publish_device_list(pool, profile_key, list).await;
        super::own_records_landed::write_ended(ready, "device list", written.as_ref().ok());
        match written {
            Ok(outcome) => {
                super::own_records_landed::missed(&self.transport, &outcome, "device list");
            }
            Err(e) => tracing::warn!(error = %e, "own records: device list not written"),
        }
    }

    async fn friend_list(
        &self,
        pool: &dyn RecordPort,
        stored: &Stored,
    ) -> Option<(String, zeroize::Zeroizing<String>)> {
        let held = self
            .owner()
            .hold(
                pool,
                OwnedRecord::FriendList,
                &stored.friend_list,
                |key, owner| async move { friends::open_friend_list(pool, &key, &owner).await },
                || async move {
                    let (lease, key, owner, outcome) = friends::create_friend_list(pool).await?;
                    super::own_records_landed::missed(
                        &self.transport,
                        &outcome,
                        "empty friend list",
                    );
                    Ok((lease, key, owner))
                },
            )
            .await?;
        Some((held.key, held.keypair))
    }

    async fn account(&self, pool: &dyn RecordPort, stored: &Stored, display_name: &str) {
        let now_ms = self.presence.clock().now_ms();
        let secret = &self.secret;
        self.owner()
            .hold(
                pool,
                OwnedRecord::Account,
                &stored.account,
                |key, owner| async move {
                    let encryption_key = rekindle_crypto::DhtRecordKey::derive_account_key(secret);
                    account::AccountRecord::open(pool, &key, &owner, encryption_key)
                        .await
                        .map(|record| record.lease())
                },
                || async move {
                    let encryption_key = rekindle_crypto::DhtRecordKey::derive_account_key(secret);
                    let (record, owner, outcome) = account::AccountRecord::create(
                        pool,
                        encryption_key,
                        display_name,
                        "",
                        now_ms,
                    )
                    .await?;
                    super::own_records_landed::missed(&self.transport, &outcome, "account header");
                    Ok((record.lease(), record.record_key(), owner))
                },
            )
            .await;
    }

    /// Our display name as it stands now, not as it was at unlock: a
    /// rename made before the network came up is the one the records
    /// publish (walk 23 B12). `None` once the identity is locked.
    fn display_name(&self) -> Option<String> {
        (self.session.read().as_ref()).map(|s| s.identity.display_name.clone())
    }

    /// A rename made while the records were written (`published` is the
    /// name they hold) found no profile to write (`own_profile::set_nickname`):
    /// written now that the projection names it.
    async fn publish_renamed(&self, published: &str) {
        let Some(current) = self.display_name().filter(|now| now != published) else {
            return;
        };
        if let Err(e) = (self.presence)
            .write_profile(
                rekindle_types::dht_layout::profile::DISPLAY_NAME,
                current.into_bytes(),
            )
            .await
        {
            tracing::warn!(error = %e, "own records: the new display name not published");
        }
    }

    /// Write the profile and friend-list keys into the session projection.
    fn project_contact_keys(
        &self,
        keys: &OwnRecordKeys,
        (profile_owner, friend_list_owner): (
            Option<zeroize::Zeroizing<String>>,
            Option<zeroize::Zeroizing<String>>,
        ),
    ) {
        let mut guard = self.session.write();
        let Some(session) = guard.as_mut() else {
            return;
        };
        let identity = &mut session.identity;
        if let Some(key) = &keys.profile {
            identity.profile_dht_key.clone_from(key);
        }
        if let Some(key) = &keys.friend_list {
            identity.friend_list_dht_key.clone_from(key);
        }
        identity.profile_owner_keypair = profile_owner;
        identity.friend_list_owner_keypair = friend_list_owner;
    }
}

/// Move our profile to a new record under a fresh owner key (a block, so
/// the blocked user's copy of the old key finds nothing), saved by the
/// owned-record rule (`super::owned_record`): the new vault entry, then
/// its key in the database (a crash between the two is repaired at the
/// next unlock, which follows the vault), then the projection; the old
/// record is released and our status is written to the new one. The new
/// record's key.
///
/// # Errors
/// No unlocked identity, or the record could not be created or saved
/// (the new record is released and nothing changes).
pub(crate) async fn rotate_profile(
    ctx: &crate::daemon::dispatch::DaemonContext,
) -> Result<String, String> {
    let transport = ctx
        .transport
        .read()
        .clone()
        .ok_or("transport not started")?;
    let pool = transport.require_records().map_err(|e| e.to_string())?;
    let (owner, display_name) = ctx
        .session
        .read()
        .as_ref()
        .map(|s| {
            (
                s.identity.public_key_hex.clone(),
                s.identity.display_name.clone(),
            )
        })
        .ok_or("no identity is unlocked")?;
    let device_list = super::own_prekeys::device_list_of(ctx, &owner).await?;
    let route_blob = transport.personal_route_blob().unwrap_or_default();
    let status_message = ctx.own_presence.view().status_message;
    let (lease, key, keypair, publication) = profile::create_profile(
        pool.as_ref(),
        profile::ProfileFields {
            display_name: &display_name,
            status_message: &status_message,
            prekey_records: Some(&device_list),
            route_blob: &route_blob,
        },
    )
    .await
    .map_err(|e| format!("create new profile record: {e}"))?;
    let outcome = publication.fields;
    if outcome.missed() {
        tracing::warn!(?outcome, "rotated profile not stored at consensus");
    }
    let saved = Owner {
        vault: &ctx.vault,
        db: &ctx.db,
        public_key: &owner,
    }
    .save(OwnedRecord::Profile, &key, &keypair)
    .await;
    if let Err(e) = saved {
        pool.release(lease).await;
        return Err(e);
    }
    if let Some(session) = ctx.session.write().as_mut() {
        session.identity.profile_dht_key.clone_from(&key);
        session.identity.profile_owner_keypair = Some(keypair);
    }
    // The old profile is no longer ours to write.
    let old = ctx.own_profile_lease.lock().replace(lease);
    if let Some(old) = old {
        pool.release(old).await;
    }
    ctx.own_presence.republish();
    Ok(key)
}
