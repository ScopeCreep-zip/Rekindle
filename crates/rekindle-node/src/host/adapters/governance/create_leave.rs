//! Creating and leaving a community on the Host (plan E3.1 D1b), both
//! modes. Creation runs `rekindle_governance_runtime::create_community`
//! and stores what the window reads back: the projected channels, roles and
//! categories, and our own member row. Leaving stops the community's tasks,
//! releases our registry slot (`operations::community::leave_community`),
//! tells the mesh, returns the records to the pool and forgets every key,
//! row and store entry of the community. The departure is what triggers
//! the remaining members' key rotation (`community_rpc/leave.rs` until
//! E3.5).

use rekindle_types::channel_keys::KeyScope;
use rekindle_types::dto::community::CommunityCreated;
use rekindle_types::governance::{AdmissionMode, GovernanceEntry};
use rekindle_types::id::ChannelId;

use super::{HoldEnd, HostGovernance};
use crate::host::adapters::outbox::MEMBERSHIP_ENDED;

/// Creating requires attachment. The anchor's one-time owner key only
/// lives within the active reservation and create (ADR 0011).
pub(crate) const NOT_CONNECTED: &str = "Not connected to the network yet; try again when connected";

/// How long a left community's tasks get to stop.
const COMMUNITY_STOP_DEADLINE: std::time::Duration = rekindle_types::config::SESSION_STOP_DEADLINE;
const LEFT: &str = "You left this community.";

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
                .await;
        }
        if !self.transport().is_ok_and(|node| node.is_ready()) {
            tracing::warn!("community create refused while detached");
            return Err(NOT_CONNECTED.into());
        }
        let id = rekindle_governance_runtime::create_community(self, name, admission)
            .await
            .map_err(|e| format!("community create failed: {e}"))?;
        self.store_created(id.clone(), name, description)
            .await
            .inspect_err(|_| {
                tracing::warn!(community = %id, "community create could not store its local projection");
            })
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

    /// Leave `membership`'s community once, serialized with joins and
    /// withdrawals. A held departure is resumed by the unlock stage.
    ///
    /// An unadmitted join withdraws locally (plan SU1). It authors no
    /// `MemberLeft`, `Departed` beat or departure notice.
    ///
    /// # Errors
    /// The transport is down, no identity is unlocked, or forgetting the
    /// community failed.
    pub(crate) async fn leave(
        &self,
        membership: &rekindle_transport::CommunityMembership,
    ) -> Result<(), String> {
        // Join, voluntary leave and a retried refusal can all target the
        // same membership. Serialize their decisions through teardown.
        let lock = self.ctx.community_joins.of(&membership.anchor);
        let _joining = lock.lock().await;
        if !self.holds_community(&membership.anchor) {
            return Ok(());
        }
        self.start_departure(membership).await
    }

    /// Start a new voluntary departure or resume one saved before unlock.
    /// The caller holds the join lock.
    async fn start_departure(
        &self,
        membership: &rekindle_transport::CommunityMembership,
    ) -> Result<(), String> {
        let id = membership.anchor.clone();
        let end = HoldEnd::Left;
        self.transport().map_err(|e| e.to_string())?;
        // The `MemberLeft` op goes on our member record first, while the
        // community's state and our pseudonym are still here (plan E3.2),
        // unless our merged state never admitted our join (decided in the
        // state the op would be built on, `apply::write_departure`).
        use rekindle_governance_runtime::deps::GovernanceRuntimeDeps as _;
        use rekindle_governance_runtime::moderation::LeaveOutcome;
        let departure = rekindle_governance_runtime::moderation::leave(self, &id)
            .await
            .map_err(|e| format!("community leave op: {e}"))?;
        match departure {
            LeaveOutcome::Withdrawn => {
                tracing::warn!(
                    community = %id,
                    "our join is not admitted by our merged state: withdrawn locally, nothing authored"
                );
                return self.withdraw_locally(&id, end).await;
            }
            // Catching up (plan E3.2 S7d-keys.8; lead rulings 2026-11-24: a
            // leave is never refused while catching up, and it takes effect
            // locally at once and durably): the community leaves every list
            // and its content keys go now, the departure is persisted, and
            // our held `MemberLeft` is signed in the background; the rest
            // of the leave runs once it signed, or at once on a restore
            // (the op is never signed, and the person has left locally). A
            // restart before then resumes it ([`Self::resume_departure`]).
            LeaveOutcome::Held { op_id } => {
                self.leave_locally(&id, end).await?;
                let barrier = self.ctx.communities.unlock_barriers().of(&id);
                let governance = self.clone();
                let membership = membership.clone();
                self.scope().spawn_or_drop("held leave", async move {
                    if let Err(fact) = barrier.written(&op_id).await {
                        tracing::warn!(
                            community = %membership.anchor,
                            last_seq = fact.last_seq,
                            "leave: a restore was detected, our MemberLeft is never signed"
                        );
                    }
                    let lock = governance.ctx.community_joins.of(&membership.anchor);
                    let _joining = lock.lock().await;
                    if let Err(error) = governance.depart_and_forget(&membership, end).await {
                        tracing::warn!(community = %membership.anchor, %error, "leave not completed");
                    }
                });
                return Ok(());
            }
            LeaveOutcome::Left => {
                if !self.record_departure(&id, false).await? {
                    self.ctx.publish_event(end.event(&id));
                }
            }
        }
        self.depart_and_forget(membership, end).await
    }

    /// Withdraw a join our merged state never admitted (plan SU1): its
    /// tasks, keys and queued ops go, then the community is forgotten;
    /// nothing is authored. The caller holds the join lock.
    pub(super) async fn withdraw_locally(&self, id: &str, end: HoldEnd) -> Result<(), String> {
        // On unlock a recorded departure may resolve to Withdrawn.
        // It still needs its final teardown.
        let held = self
            .ctx
            .communities
            .map()
            .read()
            .get(id)
            .is_some_and(|state| {
                if state.departing {
                    end == HoldEnd::Left
                } else {
                    state.own_removal.is_none()
                }
            });
        if !held {
            return Ok(());
        }
        let transport = self.transport().map_err(|e| e.to_string())?;
        self.stop_community_tasks(id).await;
        self.ctx.mek_cache.write().remove_community(id);
        self.forget_community(&transport, id, end).await
    }

    /// The leave's local half, at once and durably (plan E3.2 S7d-keys.8,
    /// lead ruling 2026-11-24): the community is marked departing in the
    /// store and on its row (awaited: a restart finds it), drops out of
    /// the session's list (the list, the views and every request resolve
    /// through it), and loses its content keys, queued key transfers,
    /// bootstrap answers and waiting posts. What signs and publishes our
    /// `MemberLeft` stays until the leave completes: the governance state,
    /// the device key, the member record and the registry slot keys.
    ///
    /// # Errors
    /// No identity is unlocked, or the row could not be written.
    async fn leave_locally(&self, id: &str, end: HoldEnd) -> Result<(), String> {
        let already_departing = self.record_departure(id, true).await?;
        if !already_departing {
            self.ctx.publish_event(end.event(id));
        }
        self.forget_content_keys(id);
        self.ctx.mek_cache.write().remove_community(id);
        tracing::info!(community = %id, "left locally; our MemberLeft is held");
        Ok(())
    }

    /// Record departure and cancel the outbox together before tearing down
    /// the transport. Return whether a held leave already told the frontends.
    async fn record_departure(&self, id: &str, held: bool) -> Result<bool, String> {
        let owner = self
            .ctx
            .require_owner()
            .map_err(|_| "no identity is unlocked")?;
        let db = self.ctx.db.current().map_err(|e| e.to_string())?;
        let cid = id.to_owned();
        let cancelled = db
            .call(move |conn| {
                use rekindle_db::repo::communities::{set, Column};
                let tx = conn.transaction()?;
                set(&tx, &owner, &cid, Column::Departing, 1_i64)?;
                let cancelled = crate::host::adapters::outbox::cancel_community_work(
                    &tx, &owner, &cid, held, LEFT,
                )?;
                tx.commit()?;
                Ok(cancelled)
            })
            .await
            .map_err(|e| format!("the leave was not stored: {e}"))?;
        let already_departing =
            self.ctx
                .communities
                .map()
                .write()
                .get_mut(id)
                .is_some_and(|state| {
                    state.departure_running = true;
                    std::mem::replace(&mut state.departing, true)
                });
        if let Some(session) = self.ctx.session.write().as_mut() {
            session.leave_community(id);
        }
        self.finish_cancelled_work(id, cancelled, LEFT);
        Ok(already_departing)
    }

    /// Resume a leave that took effect locally before this unlock (plan
    /// E3.2 S7d-keys.8): once per unlock, the leave runs again in the
    /// background (its `MemberLeft` held until the barrier passed, then
    /// the community forgotten). False for a community we are not leaving.
    pub(super) fn resume_departure(&self, id: &str) -> bool {
        use rekindle_governance_runtime::GovernanceRuntimeDeps as _;
        let membership = {
            let mut map = self.ctx.communities.map().write();
            let Some(state) = map.get_mut(id).filter(|state| state.departing) else {
                return false;
            };
            if std::mem::replace(&mut state.departure_running, true) {
                return true;
            }
            super::loader::membership(state)
        };
        let governance = self.clone();
        self.scope().spawn_or_drop("resumed leave", async move {
            let lock = governance.ctx.community_joins.of(&membership.anchor);
            let _joining = lock.lock().await;
            if let Err(error) = governance.start_departure(&membership).await {
                tracing::warn!(community = %membership.anchor, %error, "resumed leave not completed");
            }
        });
        true
    }

    /// The leave past our `MemberLeft`: our `Departed` beat, the
    /// community's loops stopped, the departure notice, then the
    /// community forgotten; `end` names the event its frontends hear.
    async fn depart_and_forget(
        &self,
        membership: &rekindle_transport::CommunityMembership,
        end: HoldEnd,
    ) -> Result<(), String> {
        let id = membership.anchor.clone();
        let transport = self.transport().map_err(|e| e.to_string())?;
        // Then our `Departed` beat, which ends the community's beats.
        crate::host::adapters::presence::depart(&self.ctx, &id).await;
        let signing_key = self
            .ctx
            .signing_key
            .read()
            .as_ref()
            .map(|k| zeroize::Zeroizing::new(*k.as_bytes()))
            .ok_or("no identity is unlocked")?;
        self.stop_community_tasks(&id).await;
        let left = rekindle_transport::operations::community::leave_community(
            &transport,
            membership,
            &self.ctx.mek_cache,
            &signing_key,
            self.ctx.clock.now_secs(),
        )
        .await
        .map_err(|e| format!("community leave failed: {e}"))?;
        self.send_before_teardown(&id, &left.departure_notice).await;
        self.forget_community(&transport, &id, end).await
    }

    /// Stop the community's loops, so none writes to a record the leave
    /// clears or closes.
    async fn stop_community_tasks(&self, id: &str) {
        // Our voice session there ends with it (`host::own_voice`); the
        // `Departed` beat already says nothing more than its state.
        self.ctx.own_voice.leave_community(id);
        let daemon_tasks = self.ctx.community_scopes.lock().remove(id);
        let store_tasks = self
            .ctx
            .communities
            .map()
            .read()
            .get(id)
            .and_then(|c| c.tasks.clone());
        for tasks in [daemon_tasks, store_tasks].into_iter().flatten() {
            if let Err(stuck) = tasks.shutdown(COMMUNITY_STOP_DEADLINE).await {
                tracing::warn!(community = %id, %stuck, "community tasks did not stop in time");
            }
        }
    }

    /// Forget the community locally: its watch ring, leases, keys, queued
    /// rows, store entry and stored membership.
    async fn forget_community(
        &self,
        transport: &rekindle_transport::TransportNode,
        id: &str,
        end: HoldEnd,
    ) -> Result<(), String> {
        // A follow-up a rebuild scheduled after the loops stopped started
        // on a fresh community scope: stop it before the ring is released.
        let late_tasks = self.ctx.community_scopes.lock().remove(id);
        if let Some(tasks) = late_tasks {
            if let Err(stuck) = tasks.shutdown(COMMUNITY_STOP_DEADLINE).await {
                tracing::warn!(community = %id, %stuck, "community tasks did not stop in time");
            }
        }
        self.release_watch_ring(id).await;
        let (leases, ring_leases) = self.ctx.communities.take_leases(id);
        if let Some(subs) = self.ctx.subscriptions.read().as_ref() {
            subs.teardown_community(id);
        }
        for lease in leases.all().chain(ring_leases) {
            rekindle_transport::broadcast::dht_writes::release(transport, lease).await;
        }
        self.forget_left_community(id, end).await
    }

    /// The local half of [`Self::forget_community`], once its records are
    /// released: keys, queued key transfers (awaited, so none is attempted
    /// after the leave), bootstrap answers, waiting posts, store entry and
    /// stored membership; `end` names the event its frontends hear.
    pub(crate) async fn forget_left_community(&self, id: &str, end: HoldEnd) -> Result<(), String> {
        if !self.ctx.communities.map().read().contains_key(id) {
            return Ok(());
        }
        self.forget_join_inbox_owners(id).await;
        let cancelled = crate::host::session::forget_membership(
            &self.ctx.session,
            &self.ctx.db,
            &self.ctx.vault,
            id,
        )
        .await
        .map_err(|e| format!("community left but not forgotten: {e}"))?;
        self.finish_cancelled_work(id, cancelled, MEMBERSHIP_ENDED);
        self.forget_keys(id);
        self.drop_community_entry(id, end);
        self.audit_left(id);
        tracing::info!(community = %id, "left community");
        Ok(())
    }

    /// Drop `id`'s store entry and tell every frontend, once, why: the one
    /// step of each self-removal that ends our hold of a community
    /// ([`HoldEnd`]). `Forgotten` (a leave, a Forget after a removal) is
    /// device-scoped (`EventScope::Device`), so it reaches the buddy list,
    /// every community window, the CLI and the TUI although the
    /// community's subscription state is already torn down. A withdrawn
    /// join publishes only `JoinWithdrawn` (desktop audience: every
    /// post-login window): the buddy list and the TUI drop the community,
    /// a community window holding it keeps it and shows the withdrawal. A
    /// repeat for a community already gone is a no-op on every frontend.
    fn drop_community_entry(&self, id: &str, end: HoldEnd) {
        let announced = end == HoldEnd::Left
            && self
                .ctx
                .communities
                .map()
                .read()
                .get(id)
                .is_some_and(|state| state.departing);
        self.ctx.communities.remove(id);
        if !announced {
            self.ctx.publish_event(end.event(id));
        }
    }

    /// Gossip our departure (or our quit's hint) to the mesh before the
    /// teardown, every peer's send awaited
    /// ([`Self::send_to_mesh_awaited`]).
    pub(crate) async fn send_before_teardown(
        &self,
        community: &str,
        notice: &rekindle_codec::community::envelope::CommunityEnvelope,
    ) {
        match self.send_to_mesh_awaited(community, notice).await {
            Ok(0) => tracing::info!("gossip before teardown: handed off to no peer"),
            Ok(handed_off) => tracing::debug!(handed_off, "gossip before teardown handed off"),
            Err(error) => tracing::warn!(%error, "gossip before teardown not sent"),
        }
    }

    /// Every key of every scope of `community`, stored and live, ours and
    /// the shell's: a member who left keeps nothing that opens the
    /// community's past or future traffic.
    pub(super) fn forget_keys(&self, community: &str) {
        self.forget_content_keys(community);
        if let Some(vault) = self.ctx.vault.lock().as_ref() {
            let slot = rekindle_vault::VaultKey::SlotKeypair {
                community: community.to_owned(),
            };
            if let Err(e) = vault.delete(&slot) {
                tracing::warn!(community, error = %e, "slot keypair not deleted");
            }
        }
    }

    /// Every content key of `community`: each scope's MEKs and our member
    /// HPKE secret (which opens the key transfers sealed to us), stored and
    /// the shell's. A departing member drops these at once; the slot
    /// keypair stays until its registry slot is released.
    fn forget_content_keys(&self, community: &str) {
        let mut scopes = vec![KeyScope::Community];
        if let Some(c) = self.ctx.communities.map().read().get(community) {
            scopes.extend(
                c.channels
                    .iter()
                    .filter_map(|ch| ChannelId::from_hex(&ch.id).map(KeyScope::Channel)),
            );
        }
        if let Some(vault) = self.ctx.vault.lock().as_ref() {
            for scope in scopes {
                rekindle_vault::typed::mek::delete_scope_meks(vault, community, scope);
            }
            rekindle_vault::typed::community_keys::delete_member_hpke_secret(vault, community);
        }
        if let Some(shell) = &self.ctx.shell {
            shell.community_left(community);
        }
    }

    fn audit_left(&self, community: &str) {
        let (Ok(owner), Ok(db)) = (self.ctx.require_owner(), self.ctx.db.current()) else {
            return;
        };
        crate::host::audit::append(
            &self.ctx.audit_chain,
            &db,
            &self.ctx.vault,
            &owner,
            rekindle_audit::AuditKind::ChannelLeft,
            serde_json::json!({ "community_id": community }),
            self.ctx.clock.now_ms_i64(),
        );
    }
}

#[cfg(test)]
#[path = "leave_tests.rs"]
mod tests;

/// Why a Forget was refused or failed.
#[derive(Debug)]
pub(crate) enum ForgetError {
    /// We were not removed: a member leaves instead (a Forget writes no op).
    NotRemoved,
    Failed(String),
}

impl HostGovernance {
    /// Forget a community we were removed from (plan E3.2 S9 R3-5, Element's
    /// "Forget this room", Signal's delete after "removed you"): its kept
    /// history, keys, rows and store entry go. No op is written and no one
    /// is told: the removal already took us out, and the community was torn
    /// down when it was seen (`own_removal.rs`).
    ///
    /// # Errors
    /// [`ForgetError::NotRemoved`] for a community we still belong to;
    /// otherwise forgetting its rows failed.
    pub(crate) async fn forget(&self, community: &str) -> Result<(), ForgetError> {
        let lock = self.ctx.community_joins.of(community);
        let _joining = lock.lock().await;
        let gate = self
            .ctx
            .communities
            .removal_gate(community)
            .ok_or(ForgetError::NotRemoved)?;
        let _torn_down = gate.lock().await;
        if self.ctx.communities.own_removal(community).is_none() {
            return Err(ForgetError::NotRemoved);
        }
        self.ctx.mek_cache.write().remove_community(community);
        self.forget_left_community(community, HoldEnd::ForgetAfterRemoval)
            .await
            .map_err(ForgetError::Failed)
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
