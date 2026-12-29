//! Authentication factors: what a client queries before it can prove
//! anything, and the SSH keys enrolled for the unlocked identity. Each
//! request answers with the type it names
//! (`rekindle_ipc::protocol::Request::Answer`).
//!
//! The Host hands out the challenge and opens the vault with the answer. The
//! agent that holds the key is the client's own, so a terminal reached over
//! SSH uses the agent of the machine its user sits at.

use rekindle_ipc::protocol::factor::{Query, SshKeyEnrol, SshKeyList, SshKeyRevoke};
use rekindle_ipc::protocol::{FactorRequest, Handle, IpcResponse, Refusal, Request};
use rekindle_vault::{VaultError, VaultStore};

use super::identity::identity_error;
use super::{state_error, DaemonContext};
use crate::daemon::DaemonState;
use crate::host::shell_hooks::EndReason;

/// Route one factor request: the router's one arm for the domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: FactorRequest,
) -> IpcResponse {
    request.route(&Factors { ctx, state }).await
}

/// What answers every factor request.
struct Factors<'a> {
    ctx: &'a DaemonContext,
    state: DaemonState,
}

type Answer<R> = Result<<R as Request>::Answer, Refusal>;

const LOCKED: &str = "no identity is unlocked";

impl Factors<'_> {
    /// Refused unless the Host's state takes a write.
    fn writable(&self) -> Result<(), Refusal> {
        if self.state.can_write() {
            Ok(())
        } else {
            Err(Refusal::of(state_error(self.state, "write")))
        }
    }

    /// Run `ask` on the unlocked identity's vault.
    fn on_vault<T>(
        &self,
        ask: impl FnOnce(&VaultStore) -> Result<T, VaultError>,
    ) -> Result<T, Refusal> {
        let vault = self.ctx.vault.lock();
        let vault = vault.as_ref().ok_or_else(|| Refusal::new(409, LOCKED))?;
        ask(vault).map_err(|e| {
            let code = match e {
                VaultError::NoSuchKey => 404,
                VaultError::TooManyKeys => 409,
                _ => 500,
            };
            Refusal::new(code, e.to_string())
        })
    }

    /// Replacing the identity's keys failed part-way. Nothing goes on half
    /// moved: the identity is locked, and the next unlock finishes the
    /// change.
    async fn stopped(&self, why: String) -> Refusal {
        tracing::error!(error = %why, "replacing the identity's keys stopped; locking");
        if let Err(refused) = super::lifecycle::lock(self.ctx, self.state, EndReason::Lock).await {
            tracing::error!(code = refused.code, "the identity could not be locked");
        }
        Refusal::new(
            500,
            "The key was revoked, but replacing this identity's keys did not finish. \
             Unlock again to finish it.",
        )
    }
}

impl Handle<Query> for Factors<'_> {
    fn handle(&self, r: Query) -> impl std::future::Future<Output = Answer<Query>> + Send {
        std::future::ready(
            crate::host::identity::factors(&self.ctx.root, &r.identity)
                .map_err(|e| Refusal::of(identity_error(&e))),
        )
    }
}

impl Handle<SshKeyEnrol> for Factors<'_> {
    fn handle(
        &self,
        r: SshKeyEnrol,
    ) -> impl std::future::Future<Output = Answer<SshKeyEnrol>> + Send {
        std::future::ready(
            self.writable()
                .and_then(|()| self.on_vault(|vault| vault.enrol_key(&r.key, &r.signature))),
        )
    }
}

impl Handle<SshKeyList> for Factors<'_> {
    fn handle(
        &self,
        _: SshKeyList,
    ) -> impl std::future::Future<Output = Answer<SshKeyList>> + Send {
        std::future::ready(if self.state.can_query() {
            self.on_vault(VaultStore::enrolled_keys)
        } else {
            Err(Refusal::of(state_error(self.state, "query")))
        })
    }
}

/// Revoke an SSH key. The vault gets a new master key, and everything that
/// hangs on the old one is encrypted again, so a header kept from before
/// opens nothing. The other factors are not asked for anything.
impl Handle<SshKeyRevoke> for Factors<'_> {
    async fn handle(&self, r: SshKeyRevoke) -> Answer<SshKeyRevoke> {
        self.writable()?;
        let ctx = self.ctx;
        let public_key = ctx
            .require_session(|session| session.identity.public_key_hex.clone())
            .map_err(Refusal::of)?;
        let revoked = match ctx.vault.lock().as_mut() {
            Some(vault) => vault.revoke_key(&r.id),
            None => return Err(Refusal::new(409, LOCKED)),
        };
        let moving = match revoked {
            Ok(key) => key.moving_to(),
            Err(e @ VaultError::NoSuchKey) => return Err(Refusal::new(404, e.to_string())),
            Err(e @ VaultError::Unfinished) => return Err(Refusal::new(409, e.to_string())),
            Err(e) => return Err(self.stopped(e.to_string()).await),
        };
        let stores = ctx.identity_stores();
        match crate::host::identity::finish_rekey(&ctx.root, &stores, &public_key, moving).await {
            Ok(()) => Ok(()),
            Err(e) => Err(self.stopped(e.to_string()).await),
        }
    }
}

#[cfg(test)]
#[path = "factors_tests.rs"]
mod tests;
