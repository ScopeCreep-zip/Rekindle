//! The quick wipe: arming and disarming it (Protected: the gate checked the
//! identity's passphrase), the panic shortcut's trigger (Routine, refused
//! here while unarmed), and the duress passphrase's wipe at any passphrase
//! prompt. Each request answers nothing; every frontend learns the armed
//! state from `SystemEvent::QuickWipeChanged`.
//!
//! The duress passphrase lives in the unlocked identity's vault header
//! (`rekindle_vault::duress`); the panic shortcut in its
//! `app_settings.panic_shortcut`. Either trigger wipes the whole root,
//! every identity on it (`identity::wipe_now`).

use rekindle_ipc::protocol::quick_wipe::{Arm, Disarm, Trigger};
use rekindle_ipc::protocol::{Handle, IpcResponse, QuickWipeRequest, Refusal, Request};
use rekindle_vault::duress::DuressPair;
use rekindle_vault::VaultHandle;

use crate::daemon::DaemonState;
use crate::host::identity::IdentityError;

use super::identity::{refused, wipe_now, WRONG_PASSPHRASE};
use super::{state_error, DaemonContext};

/// Route one quick-wipe request: the router's one arm for the domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: QuickWipeRequest,
) -> IpcResponse {
    request.route(&QuickWipe { ctx, state }).await
}

/// What answers every quick-wipe request.
struct QuickWipe<'a> {
    ctx: &'a DaemonContext,
    state: DaemonState,
}

type Answer<R> = Result<<R as Request>::Answer, Refusal>;

impl QuickWipe<'_> {
    /// The unlocked identity's key, in a state that takes a write.
    fn owner(&self) -> Result<String, Refusal> {
        if !self.state.can_write() {
            return Err(Refusal::of(state_error(self.state, "write")));
        }
        self.ctx.require_owner().map_err(Refusal::of)
    }

    /// The quick wipe's new state for every frontend: the desktop registers
    /// or releases the panic shortcut on it, so a chord is live the moment
    /// its arming commits, never only from the next unlock.
    fn changed(&self, armed: bool, shortcut: Option<String>) {
        use rekindle_types::subscription_events::{SubscriptionEvent, SystemEvent};
        self.ctx
            .publish_event(SubscriptionEvent::System(SystemEvent::QuickWipeChanged {
                armed,
                shortcut,
            }));
    }
}

/// Write `pair` into the unlocked identity's vault header.
fn store_pair(vault: &VaultHandle, pair: &DuressPair) -> Result<(), IdentityError> {
    match vault.lock().as_ref() {
        Some(vault) => Ok(vault.set_duress(pair)?),
        None => Err(IdentityError::Storage("no identity is unlocked".into())),
    }
}

/// The duress passphrase matched: wipe, and answer as a wrong passphrase is
/// answered, so the one who typed it and anyone watching learn nothing from
/// the answer.
pub(crate) async fn on_duress(ctx: &DaemonContext) -> Refusal {
    tracing::info!("quick wipe triggered");
    match wipe_now(ctx, ctx.lifecycle.current()).await {
        Ok(()) => Refusal::new(401, WRONG_PASSPHRASE),
        Err(refused) => refused,
    }
}

/// The duress passphrase into the vault header (one atomic rewrite), the
/// panic shortcut (or none) into `app_settings`.
impl Handle<Arm> for QuickWipe<'_> {
    async fn handle(&self, r: Arm) -> Answer<Arm> {
        let owner = self.owner()?;
        let db = self.ctx.require_db().map_err(Refusal::of)?;
        let ctx = self.ctx;
        let (root, pk, vault) = (ctx.root.clone(), owner.clone(), ctx.vault.clone());
        let duress = r.duress_passphrase;
        let armed = rekindle_lifecycle::run_blocking(move || {
            // A duress passphrase that opens the vault would wipe every unlock.
            match crate::host::identity::passphrase_matches(&root, &pk, &duress) {
                Ok(true) => return Err(None),
                Ok(false) | Err(IdentityError::Duress) => {}
                Err(e) => return Err(Some(e)),
            }
            rekindle_vault::header::read(&root.identity_vault(&pk))
                .and_then(|header| DuressPair::armed(&duress, header.stretch))
                .map_err(IdentityError::Vault)
                .and_then(|pair| store_pair(&vault, &pair))
                .map_err(Some)
        })
        .await;
        match armed {
            Ok(Ok(())) => {}
            Ok(Err(None)) => {
                return Err(Refusal::new(
                    400,
                    "the duress passphrase must differ from the identity's passphrase",
                ))
            }
            Ok(Err(Some(e))) => return Err(refused(&e)),
            Err(e) => return Err(Refusal::new(500, format!("quick wipe not armed: {e}"))),
        }
        let stored = r.shortcut.clone();
        db.call(move |conn| {
            rekindle_db::repo::preferences::set_panic_shortcut(conn, &owner, stored.as_deref())
        })
        .await
        .map_err(|e| Refusal::new(500, format!("panic shortcut not saved: {e}")))?;
        self.changed(true, r.shortcut);
        Ok(())
    }
}

/// Random bytes in the header's duress pair again, the panic shortcut
/// cleared.
impl Handle<Disarm> for QuickWipe<'_> {
    async fn handle(&self, _: Disarm) -> Answer<Disarm> {
        let owner = self.owner()?;
        let db = self.ctx.require_db().map_err(Refusal::of)?;
        let vault = self.ctx.vault.clone();
        rekindle_lifecycle::run_blocking(move || store_pair(&vault, &DuressPair::unarmed()))
            .await
            .map_err(|e| e.to_string())
            .and_then(|stored| stored.map_err(|e| e.to_string()))
            .map_err(|e| Refusal::new(500, format!("quick wipe not disarmed: {e}")))?;
        db.call(move |conn| rekindle_db::repo::preferences::set_panic_shortcut(conn, &owner, None))
            .await
            .map_err(|e| Refusal::new(500, format!("panic shortcut not cleared: {e}")))?;
        self.changed(false, None);
        Ok(())
    }
}

/// The panic shortcut's wipe; 409 while no shortcut is armed.
impl Handle<Trigger> for QuickWipe<'_> {
    async fn handle(&self, _: Trigger) -> Answer<Trigger> {
        let owner = self.owner()?;
        let db = self.ctx.require_db().map_err(Refusal::of)?;
        let armed = db
            .call(move |conn| rekindle_db::repo::preferences::panic_shortcut(conn, &owner))
            .await
            .map_err(|e| Refusal::new(500, format!("panic shortcut unreadable: {e}")))?;
        if armed.is_none() {
            return Err(Refusal::new(409, "the quick wipe's shortcut is not armed"));
        }
        tracing::info!("quick wipe triggered");
        wipe_now(self.ctx, self.state).await
    }
}
