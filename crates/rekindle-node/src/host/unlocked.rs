//! The unlocked identity's host state, one implementation for the daemon's
//! `Unlock` and the GUI's login (plan D3.1): what an unlock installs (the
//! signing key, the session projection, the MEKs,
//! the audit chain, the trusted clients, the friend authority) and what a
//! lock takes out again.

use rekindle_types::hybrid_time::TimeScope;
use zeroize::Zeroizing;

use super::identity::Unlocked;
use crate::daemon::dispatch::DaemonContext;

/// What an install hands the caller.
pub struct Installed {
    pub view: rekindle_types::dto::identity::IdentityView,
    /// The Ed25519 identity secret.
    pub secret: Zeroizing<[u8; 32]>,
    /// What the audit chain's restore found, when it ran.
    pub audit: Option<rekindle_audit::Restored>,
}

/// Install `unlocked` (its vault and database are in the host's stores
/// already, `host::identity::{create, unlock}`).
///
/// # Errors
/// The session projection cannot be loaded; everything installed is taken
/// out again.
pub(crate) async fn install(ctx: &DaemonContext, unlocked: Unlocked) -> Result<Installed, String> {
    let Unlocked {
        public_key,
        display_name,
        secret,
        friend_store,
        failed_attempts,
    } = unlocked;
    let view = match super::identity::view(public_key, display_name) {
        Ok(view) => view,
        Err(e) => {
            release(ctx).await;
            return Err(e.to_string());
        }
    };
    *ctx.signing_key.write() = Some(crate::state::signing_key::SigningKeyHandle::new(*secret));
    *ctx.friend_store.write() = Some(friend_store);

    // The session is projected from the identity's stores (plan D1).
    let loaded = match ctx.db.current() {
        Ok(db) => super::session::load(
            &db,
            &ctx.vault,
            &view.public_key,
            ctx.rng.as_ref(),
            ctx.clock.now_ms_i64(),
        )
        .await
        .map_err(|e| format!("session: {e}")),
        Err(e) => Err(format!("session: {e}")),
    };
    let session = match loaded {
        Ok(session) => session,
        Err(e) => {
            release(ctx).await;
            return Err(e);
        }
    };
    *ctx.session.write() = Some(session);
    // Before anything is written: a time given out in an earlier run is
    // never given out again, so without its floors the unlock fails.
    if let Err(e) = resume_time(ctx, &view.public_key).await {
        release(ctx).await;
        return Err(e);
    }
    // A download the last Host left running resumes only when asked.
    super::transfers::pause_interrupted(ctx).await;
    let audit = restore_audit(ctx, &view.public_key, failed_attempts).await;
    // The identity's trusted clients get their clearance back (plan D1).
    if let Err(error) = crate::daemon::clients::load(ctx).await {
        release(ctx).await;
        return Err(error);
    }
    raise_memory_notice(ctx, &held_secrets_locked(ctx));
    Ok(Installed {
        view,
        secret,
        audit,
    })
}

/// Let the time authority go on from the floors `owner`'s last run stored, and
/// begin this unlock's epoch, stored before anything carries it: the history
/// is served and the events are published in it (plan D3.2).
pub(crate) async fn resume_time(ctx: &DaemonContext, owner: &str) -> Result<(), String> {
    use rekindle_db::repo::{history_epochs, time_floors};
    let db = ctx.db.current().map_err(|e| format!("time floors: {e}"))?;
    let key = owner.to_owned();
    let floors = db
        .call(move |conn| time_floors::all(conn, &key))
        .await
        .map_err(|e| format!("time floors: {e}"))?;
    ctx.clock.resume(floors);
    let begun = (ctx.clock.begin_host_epoch()).map_err(|e| e.to_string())?;
    let key = owner.to_owned();
    db.call(move |conn| {
        let tx = conn.unchecked_transaction()?;
        time_floors::begin_epoch(&tx, &key, &TimeScope::Host, begun.time, begun.epoch)?;
        history_epochs::begin(&tx, &key, begun.epoch)?;
        tx.commit()
    })
    .await
    .map_err(|e| format!("this unlock's epoch: {e}"))?;
    ctx.journal.begin(begun.epoch);
    Ok(())
}

/// Raise [`memory_notice`] for `locked`, standing: it is raised during the
/// install, before any frontend has connected, and holds for the session,
/// so each frontend that connects later is shown it (plan E7.1).
fn raise_memory_notice(ctx: &DaemonContext, locked: &[bool]) {
    if let Some(notice) = memory_notice(locked, ctx.alert_id()) {
        ctx.publish_standing(notice);
    }
}

/// Whether each secret the unlocked identity holds for the session (the
/// vault's entry key, the signing key) sits in locked pages.
fn held_secrets_locked(ctx: &DaemonContext) -> [bool; 2] {
    let vault = ctx
        .vault
        .lock()
        .as_ref()
        .is_none_or(rekindle_vault::VaultStore::entry_key_locked);
    let signing = ctx
        .signing_key
        .read()
        .as_ref()
        .is_none_or(crate::state::signing_key::SigningKeyHandle::is_locked);
    [vault, signing]
}

/// The notice an unlock raises once when the OS refused to lock any held
/// secret (plan E7.1: "A failed lock is logged and the key still loads";
/// the user is told too, as GnuPG warns of insecure memory): the key may
/// reach swap, and raising the lock limit (`ulimit -l`) fixes it.
pub(crate) fn memory_notice(
    locked: &[bool],
    id: String,
) -> Option<rekindle_types::subscription_events::SubscriptionEvent> {
    use rekindle_types::subscription_events::{NotificationEvent, SubscriptionEvent};
    let refused = locked.iter().filter(|l| !**l).count();
    (refused > 0).then(|| {
        tracing::warn!(
            refused,
            "the unlocked identity's keys are not in locked memory"
        );
        SubscriptionEvent::Notification(NotificationEvent::SystemAlert {
            id,
            title: "Keys not in locked memory".into(),
            subject: None,
            body: "The system refused to lock this identity's keys in memory, so they may be \
                   written to swap. Rekindle keeps running; raise the locked-memory limit \
                   (ulimit -l) to protect them."
                .into(),
        })
    })
}

/// Take the unlocked identity out, last-installed first: its clients'
/// clearance, the cached channel keys, the signing key (zeroized on drop),
/// the audit chain, the session, then the database and
/// vault (plan D1).
pub(crate) async fn release(ctx: &DaemonContext) {
    // Every action held for this identity goes with it (plan D3.3).
    if let Ok(owner) = ctx.require_owner() {
        ctx.intents.clear_matching(|held| held.identity == owner);
        ctx.undo.clear_matching(|held| held.identity == owner);
    }
    // A skin on trial was never stored: the next unlock shows the choice.
    ctx.skin.trial.clear();
    ctx.skin.failures.clear();
    ctx.skin.held_presses.clear();
    crate::daemon::clients::unload(ctx).await;
    ctx.mek_cache.write().clear();
    *ctx.signing_key.write() = None;
    super::audit::close(&ctx.audit_chain);
    *ctx.session.write() = None;
    super::workspace::forget(ctx);
    ctx.clock.forget();
    // The 1:1 receive state is the identity's, and so are the probes and
    // the profile and prekey leases (their pool ends with the unlock).
    *ctx.friend_store.write() = None;
    ctx.friend_stores.clear();
    ctx.friend_watches.clear();
    ctx.pending_creations.clear();
    *ctx.own_profile_lease.lock() = None;
    *ctx.own_prekey_lease.lock() = None;
    if let Some(transport) = ctx.transport.read().as_ref() {
        transport.relay().clear_probes();
    }
    super::identity::lock(&ctx.identity_stores()).await;
    // No event of this session replays into the next (plan D3.2).
    match ctx.clock.begin_host_epoch() {
        Ok(begun) => ctx.journal.begin(begun.epoch),
        // The identity is out, and that is what a lock owes. Without an epoch
        // to publish in, the node stops, and its next start says why.
        Err(e) => {
            tracing::error!(error = %e, "no epoch to go on in after the lock");
            ctx.journal.clear();
            ctx.shutdown
                .request(crate::daemon::shutdown::ExitReason::EpochNotStored);
        }
    }
}

/// Open the identity's audit chain and record the wrong passphrases the
/// unlock cleared; what the restore found, when it ran.
async fn restore_audit(
    ctx: &DaemonContext,
    owner: &str,
    failures: u32,
) -> Option<rekindle_audit::Restored> {
    let db = ctx.db.current().ok()?;
    match super::audit::restore(&ctx.audit_chain, &db, &ctx.vault, owner).await {
        Ok(restored) => {
            if let rekindle_audit::Restored::Truncated { anchor_cursor } = restored {
                tracing::error!(anchor_cursor, "audit chain truncated between sessions");
            }
            super::audit::record_unlock_failures(
                &ctx.audit_chain,
                &db,
                &ctx.vault,
                owner,
                failures,
                ctx.clock.now_ms_i64(),
            );
            Some(restored)
        }
        Err(e) => {
            tracing::warn!(error = %e, "audit chain not restored");
            None
        }
    }
}

#[cfg(test)]
#[path = "unlocked_tests.rs"]
mod tests;
