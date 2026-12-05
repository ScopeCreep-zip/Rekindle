//! Create a community, store its projection, and activate it on the Host.

use rekindle_governance_runtime::GovernanceRuntimeError;
use rekindle_types::dto::community::CommunityCreated;
use rekindle_types::governance::{AdmissionMode, GovernanceEntry};

use super::HostGovernance;

/// Why a create is refused before it starts: Veilid's DHT is online only
/// while the public internet is ready (0.5.8 `storage_manager/mod.rs:1096-1104`),
/// and a create cannot be held for later (the anchor's one-time key, ADR
/// 0011), so it waits for the network rather than queueing.
pub(crate) const NOT_CONNECTED: &str = "Not connected to the network yet; try again when connected";

// Runtime errors can carry names or arbitrary adapter text. Record only
// the typed cause and, for a timeout, its numeric deadline.
fn log_create_failure(error: &GovernanceRuntimeError) {
    use GovernanceRuntimeError as Error;
    let cause = match error {
        Error::CreateTimedOut(seconds) => {
            tracing::warn!(
                cause = "CreateTimedOut",
                deadline_s = seconds,
                "community create failed"
            );
            return;
        }
        Error::NotAttached => "NotAttached",
        Error::IdentitySecretUnavailable => "IdentitySecretUnavailable",
        Error::WriteConflict(_) => "WriteConflict",
        Error::Crypto(_) => "Crypto",
        Error::Encoding(_) => "Encoding",
        Error::Adapter(_) => "Adapter",
        _ => "Governance",
    };
    tracing::warn!(cause, "community create failed");
}

impl HostGovernance {
    /// Create `name` with the genesis `admission`; `description` is written
    /// as metadata after genesis. Named `co_creators` (friends) make it a
    /// creator-set round (plan E3.2 S7s.3): the records are reserved and the
    /// genesis waits for their answers (`co_create.rs`).
    ///
    /// # Errors
    /// The creation, or storing its rows, failed.
    pub(crate) async fn create(
        &self,
        name: &str,
        description: &str,
        admission: AdmissionMode,
        co_creators: &[String],
    ) -> Result<CommunityCreated, String> {
        if !co_creators.is_empty() {
            return self
                .create_with_co_creators(name, description, admission, co_creators)
                .await
                .inspect_err(|_| {
                    tracing::warn!(cause = "CoCreatorRound", "community create failed");
                });
        }
        if !self.transport().is_ok_and(|node| node.is_ready()) {
            log_create_failure(&GovernanceRuntimeError::NotAttached);
            return Err(NOT_CONNECTED.into());
        }
        let id = rekindle_governance_runtime::create_community(self, name, admission)
            .await
            .inspect_err(log_create_failure)
            .map_err(|e| format!("community create failed: {e}"))?;
        self.store_created(id, name, description)
            .await
            .inspect_err(|_| tracing::warn!(cause = "StoreCreated", "community create failed"))
    }

    /// What a written genesis leaves to store: the description, the
    /// snapshot and our member row.
    ///
    /// # Errors
    /// A write failed (the community exists).
    pub(super) async fn store_created(
        &self,
        id: String,
        name: &str,
        description: &str,
    ) -> Result<CommunityCreated, String> {
        if !description.is_empty() {
            rekindle_governance_runtime::apply::write_entry(
                self,
                &id,
                GovernanceEntry::CommunityMeta {
                    name: Some(name.to_owned()),
                    description: Some(description.to_owned()),
                    icon_hash: None,
                    banner_hash: None,
                },
            )
            .await
            .map_err(|e| format!("community created, description not written: {e}"))?;
        }
        self.persist_governance_snapshot(&id).await;
        let pseudonym = self
            .ctx
            .communities
            .map()
            .read()
            .get(&id)
            .and_then(|c| c.my_pseudonym_key.clone())
            .ok_or("community not found after creation")?;
        let owner = self
            .ctx
            .require_owner()
            .map_err(|_| "no identity is unlocked")?;
        // No name (plan E3.4 S6), as the join's row: our card's is cached
        // when read back.
        let joined_at = self.ctx.clock.now_ms_i64();
        let db = self.ctx.db.current().map_err(|e| e.to_string())?;
        let cid = id.clone();
        db.call(move |conn| {
            rekindle_db::repo::members::insert_if_absent(conn, &owner, &cid, &pseudonym, joined_at)
        })
        .await
        .map_err(|e| format!("community created, member row not stored: {e}"))?;
        let registry_key = self
            .ctx
            .session
            .read()
            .as_ref()
            .and_then(|s| s.community(&id))
            .map_or_default(|m| m.registry_key.clone());
        Ok(CommunityCreated {
            anchor: id,
            registry_key,
            name: name.to_owned(),
            pending_co_creators: Vec::new(),
        })
    }

    /// On the daemon, bring a community created or joined off the request
    /// path up as `dispatch::community` does (the shell starts its own on
    /// the records hand-over).
    pub(crate) async fn activate_created(&self, community_id: &str) {
        if self.ctx.shell.is_none() {
            let membership =
                (self.ctx.session.read().as_ref()).and_then(|s| s.community(community_id).cloned());
            if let Some(membership) = membership {
                crate::daemon::dispatch::community::activate_community(&self.ctx, &membership)
                    .await;
            }
        }
    }

    /// Undo a create that failed after origin installed the community
    /// (its deadline, or a later write): its keys, MEK, store entry and
    /// rows go. Its records were already released; no one knew of it.
    pub(crate) async fn discard_created(&self, community: &str) {
        self.forget_keys(community);
        self.ctx.mek_cache.write().remove_community(community);
        self.ctx.communities.remove(community);
        if let Err(e) = crate::host::session::forget_membership(
            &self.ctx.session,
            &self.ctx.db,
            &self.ctx.vault,
            community,
        )
        .await
        {
            tracing::warn!(error = %e, "an unfinished community's rows were not removed");
        }
    }
}
