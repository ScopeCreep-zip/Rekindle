//! The identities on this device: creating one, listing them, unlocking and
//! locking, the unlocked one's public data, its archive, rotating its key and
//! deleting it. Each request answers with the type it names
//! (`rekindle_ipc::protocol::Request::Answer`). Every identity's storage is
//! `host::identity`'s; the unlock and the lock are `lifecycle`'s.

use base64::Engine as _;

use rekindle_transport::operations::identity as rotation;

use crate::daemon::DaemonState;
use crate::host::identity as host_identity;
use crate::host::identity::IdentityError;
use crate::host::shell_hooks::EndReason;
use rekindle_ipc::protocol::identity::{
    Create, Delete, Export, Import, List, Lock, Logout, Rotate, Show, Unlock,
};
use rekindle_ipc::protocol::{Handle, IdentityRequest, IpcResponse, Refusal, Request};
use rekindle_ipc::Caller;
use rekindle_types::dto::identity::{
    IdentityExported, IdentityImported, IdentityRotated, IdentityShown, IdentitySummary,
};
use rekindle_types::unlock::UnlockProof;

use crate::daemon::shutdown::ExitReason;

use super::{lifecycle, state_error, transition, DaemonContext};

/// Route one identity request: the router's one arm for the domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: IdentityRequest,
    caller: &Caller,
) -> IpcResponse {
    request.route(&Identities { ctx, state, caller }).await
}

/// What answers every identity request.
struct Identities<'a> {
    ctx: &'a DaemonContext,
    state: DaemonState,
    caller: &'a Caller,
}

type Answer<R> = Result<<R as Request>::Answer, Refusal>;

/// An identity failure as the IPC caller sees it: 404 unknown, 401 wrong
/// passphrase, 429 locked out (with the wait), 409 already here, 400 a
/// damaged archive, 500 anything else.
pub(crate) fn identity_error(e: &IdentityError) -> IpcResponse {
    match e {
        IdentityError::NotFound => IpcResponse::error_with_remediation(
            404,
            "no such identity on this device",
            "list them with `rekindle identity list`",
        ),
        IdentityError::WrongPassphrase => IpcResponse::error(401, WRONG_PASSPHRASE),
        IdentityError::KeyRefused => IpcResponse::error(401, e.to_string()),
        IdentityError::Locked { retry_after_ms } => IpcResponse::error(
            429,
            format!(
                "too many wrong passphrases; try again in {} s",
                retry_after_ms.div_ceil(1000)
            ),
        ),
        IdentityError::Exists => IpcResponse::error(409, e.to_string()),
        IdentityError::Corrupt(_) => IpcResponse::error(400, e.to_string()),
        _ => IpcResponse::error(500, e.to_string()),
    }
}

/// What a wrong passphrase is answered with, and so what the duress
/// passphrase is answered with too.
pub(crate) const WRONG_PASSPHRASE: &str = "Wrong passphrase";

/// [`identity_error`], as a handler refuses.
pub(crate) fn refused(e: &IdentityError) -> Refusal {
    Refusal::of(identity_error(e))
}

/// An identity failure from a passphrase prompt: the duress passphrase
/// wipes the root (`quick_wipe::on_duress`); anything else is [`refused`].
pub(crate) async fn failure(ctx: &DaemonContext, e: &IdentityError) -> Refusal {
    if matches!(e, IdentityError::Duress) {
        return super::quick_wipe::on_duress(ctx).await;
    }
    refused(e)
}

/// Create the identity's vault and database (`host::identity::create`), then
/// the one unlock pipeline (`host::unlock::run`), whose own-records stage
/// creates its DHT records once the network has a route. No transport is
/// needed: an identity made offline publishes when the network comes. A
/// failure before the unlock removes everything the creation wrote.
impl Handle<Create> for Identities<'_> {
    async fn handle(&self, r: Create) -> Answer<Create> {
        if self.state != DaemonState::Locked {
            return Err(Refusal::of(state_error(
                self.state,
                "identity creation (lock first)",
            )));
        }
        let ctx = self.ctx;
        let created = host_identity::create(
            &ctx.root,
            &ctx.identity_stores(),
            r.display_name.as_deref().map(str::trim),
            &r.passphrase,
            ctx.clock.now_ms_i64(),
            ctx.rng.as_ref(),
        )
        .await
        .map_err(|e| refused(&e))?;
        crate::host::unlock::run(ctx, self.caller, created, true).await
    }
}

/// The registry, oldest first, in any state (it holds no secret).
impl Handle<List> for Identities<'_> {
    fn handle(&self, _: List) -> impl std::future::Future<Output = Answer<List>> + Send {
        let listed = host_identity::list(&self.ctx.root)
            .and_then(|entries| {
                entries
                    .into_iter()
                    .map(|entry| {
                        Ok(IdentitySummary {
                            fingerprint: host_identity::fingerprint(&entry.public_key)?,
                            public_key: entry.public_key,
                            display_name: entry.display_name,
                            created_at: entry.created_at,
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(|e| refused(&e));
        std::future::ready(listed)
    }
}

impl Handle<Unlock> for Identities<'_> {
    async fn handle(&self, r: Unlock) -> Answer<Unlock> {
        lifecycle::unlock(self.ctx, self.state, self.caller, &r.identity, &r.proof).await
    }
}

/// Both end the unlock (its teardown announces offline first); the reason
/// tells the shell which window to show.
impl Handle<Lock> for Identities<'_> {
    async fn handle(&self, _: Lock) -> Answer<Lock> {
        lifecycle::lock(self.ctx, self.state, EndReason::Lock).await
    }
}

impl Handle<Logout> for Identities<'_> {
    async fn handle(&self, _: Logout) -> Answer<Logout> {
        lifecycle::lock(self.ctx, self.state, EndReason::Logout).await
    }
}

/// The unlocked identity's public data, `None` while locked.
impl Handle<Show> for Identities<'_> {
    fn handle(&self, _: Show) -> impl std::future::Future<Output = Answer<Show>> + Send {
        std::future::ready(self.shown())
    }
}

impl Identities<'_> {
    /// The unlocked identity as [`Show`] answers it.
    fn shown(&self) -> Answer<Show> {
        let session = self.ctx.session.read();
        let Some(session) = session.as_ref() else {
            return Ok(None);
        };
        let identity = &session.identity;
        let fingerprint =
            host_identity::fingerprint(&identity.public_key_hex).map_err(|e| refused(&e))?;
        Ok(Some(IdentityShown {
            fingerprint,
            public_key: identity.public_key_hex.clone(),
            display_name: identity.display_name.clone(),
            profile_dht_key: held(&identity.profile_dht_key),
            mailbox_dht_key: held(&identity.mailbox_dht_key),
            friend_list_dht_key: held(&identity.friend_list_dht_key),
            communities: session.communities.len(),
        }))
    }
}

/// A record key the session names, `None` while the own-records stage has
/// not yet held its record.
fn held(key: &str) -> Option<String> {
    (!key.is_empty()).then(|| key.to_string())
}

/// The unlocked identity's archive (base64), after its passphrase (a wrong
/// one counts).
impl Handle<Export> for Identities<'_> {
    async fn handle(&self, r: Export) -> Answer<Export> {
        if !self.state.can_query() {
            return Err(Refusal::of(state_error(self.state, "query")));
        }
        let ctx = self.ctx;
        let owner = ctx.require_owner().map_err(Refusal::of)?;
        match host_identity::export(
            &ctx.root,
            &ctx.identity_stores(),
            &owner,
            &r.passphrase,
            ctx.clock.now_ms(),
        ) {
            Ok(archive) => Ok(IdentityExported {
                public_key: owner,
                archive: base64::engine::general_purpose::STANDARD.encode(archive),
            }),
            Err(e) => Err(failure(ctx, &e).await),
        }
    }
}

/// Install an archived identity, locked, in any state (it touches no
/// unlocked store).
impl Handle<Import> for Identities<'_> {
    async fn handle(&self, r: Import) -> Answer<Import> {
        let ctx = self.ctx;
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&r.archive) else {
            return Err(Refusal::new(400, "invalid archive: not base64"));
        };
        match host_identity::import(
            &ctx.root,
            &ctx.identity_attempts,
            &bytes,
            &r.passphrase,
            ctx.clock.now_ms(),
            ctx.rng.as_ref(),
        )
        .await
        {
            Ok(entry) => Ok(IdentityImported {
                public_key: entry.public_key,
                display_name: entry.display_name,
            }),
            Err(e) => Err(failure(ctx, &e).await),
        }
    }
}

/// Check the passphrase, tell every friend under the old key, lock, then
/// move the identity to its new key (`host::identity::rotate`). The Host is
/// left locked; the identity unlocks under the new key.
impl Handle<Rotate> for Identities<'_> {
    async fn handle(&self, r: Rotate) -> Answer<Rotate> {
        let ctx = self.ctx;
        if !self.state.can_write() {
            return Err(Refusal::of(state_error(self.state, "write")));
        }
        ctx.require_transport().map_err(Refusal::of)?;
        let old_key = ctx.require_owner().map_err(Refusal::of)?;
        // The passphrase first: no friend hears of a rotation that then fails.
        let proof = UnlockProof::Passphrase(r.passphrase);
        if let Err(e) = host_identity::verify(
            &ctx.root,
            &ctx.identity_attempts,
            &old_key,
            &proof,
            ctx.clock.now_ms(),
        ) {
            return Err(failure(ctx, &e).await);
        }

        // The journal first: once a friend hears of the new key, losing it
        // loses the friendship, so the new secret and its set's seed are in
        // the vault before the set is published or anyone is told; an unlock
        // that finds the journal completes the rotation.
        let mut secret = zeroize::Zeroizing::new([0u8; 32]);
        let mut mint_seed = zeroize::Zeroizing::new([0u8; 32]);
        ctx.rng.fill(secret.as_mut());
        ctx.rng.fill(mint_seed.as_mut());
        let pending = rekindle_vault::typed::pending_rotation::PendingRotation {
            secret,
            mint_seed,
            issued_at_ms: ctx.clock.now_ms_i64(),
        };
        host_identity::journal_rotation(&ctx.identity_stores(), &pending)
            .map_err(|e| refused(&e))?;
        // Our prekey record's one writer until the unlock ends: no reconcile
        // from our old rows puts the old set back over the new one.
        let _writes = std::sync::Arc::clone(&ctx.own_prekey_writes)
            .lock_owned()
            .await;
        let told = match rotation::rotate_identity(
            &crate::host::adapters::friends::HostFriends::of(ctx),
            &pending.secret,
            &pending.mint_seed,
            pending.issued_at_ms,
        )
        .await
        {
            Ok(told) => told,
            Err(e) => {
                // The set was not published: no friend was told, so the
                // rotation is abandoned whole.
                if let Err(cleared) = host_identity::abandon_rotation(&ctx.identity_stores()) {
                    tracing::error!(error = %cleared, "the abandoned rotation's journal remains");
                }
                return Err(Refusal::new(500, format!("identity rotation failed: {e}")));
            }
        };
        // From here the journal holds the rotation: a refused lock or a failed
        // switch-over is completed by the next unlock.
        release_unlock(ctx, EndReason::Logout).await?;
        let entry = host_identity::rotate(
            &ctx.root,
            &ctx.identity_stores(),
            &old_key,
            &pending,
            &proof,
            ctx.clock.now_ms(),
        )
        .await
        .map_err(|e| refused(&e))?;
        Ok(IdentityRotated {
            new_public_key: entry.public_key,
            friends_notified: told.friends_notified,
        })
    }
}

/// Release the unlock if it is this identity's (which ends its DHT
/// records), then remove its files and registry entry. Protected: the gate
/// checked the passphrase.
impl Handle<Delete> for Identities<'_> {
    async fn handle(&self, r: Delete) -> Answer<Delete> {
        let ctx = self.ctx;
        if !self.state.can_write() && self.state != DaemonState::Locked {
            return Err(Refusal::of(state_error(self.state, "delete")));
        }
        let unlocked = ctx
            .session
            .read()
            .as_ref()
            .is_some_and(|s| s.identity.public_key_hex == r.identity);
        if unlocked {
            // Ending the unlock ends the session's records: the pool hands
            // them to the node's closer.
            release_unlock(ctx, EndReason::Deleted).await?;
        }
        host_identity::remove(&ctx.root, &r.identity).map_err(|e| refused(&e))
    }
}

/// The wipe itself, for the factory reset, the panic shortcut and the
/// duress passphrase: release the unlock, sweep the root, ask to stop with
/// `DataWiped`. What the node holds goes once it has stopped
/// (`host::wipe::finish`), and it starts again empty.
///
/// # Errors
/// The state takes no wipe, the unlock could not be released, or a path
/// stayed.
pub(crate) async fn wipe_now(ctx: &DaemonContext, state: DaemonState) -> Result<(), Refusal> {
    if !state.can_write() && state != DaemonState::Locked {
        return Err(Refusal::of(state_error(state, "wipe")));
    }
    if state.can_write() {
        release_unlock(ctx, EndReason::Deleted).await?;
    }
    let bus_dir = rekindle_ipc::runtime_dir()
        .map_err(|e| Refusal::new(500, format!("wipe incomplete: no runtime directory: {e}")))?;
    crate::host::wipe::sweep_root(&ctx.root, &bus_dir)
        .map_err(|e| Refusal::new(500, e.to_string()))?;
    transition(ctx, DaemonState::ShuttingDown).map_err(Refusal::of)?;
    ctx.shutdown.request(ExitReason::DataWiped);
    Ok(())
}

/// Operational → Locking → Locked, releasing everything the unlock created.
async fn release_unlock(ctx: &DaemonContext, reason: EndReason) -> Result<(), Refusal> {
    transition(ctx, DaemonState::Locking).map_err(Refusal::of)?;
    crate::host::unlock::teardown(ctx, reason).await;
    transition(ctx, DaemonState::Locked).map_err(Refusal::of)
}
