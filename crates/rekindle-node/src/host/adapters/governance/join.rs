//! Joining a community from an invite on the Host (plan E3.1 D2), both
//! modes: `rekindle_governance_runtime::join_flow` claims our slot, then
//! the membership is stored and the op set merged into the state and
//! the projection, with our own member row, and the mesh hears
//! the join once it stands: the inviter admitted it, or nobody answered
//! and it stands from the DHT (ADR 0011 "Joining works with nobody
//! online"). A join the inviter refuses is never announced or gossiped.
//! Nothing petitions anyone: admission is self-sovereign.

use rekindle_governance_runtime::{CardText, GovernanceRuntimeError};
use rekindle_types::dto::community::CommunityJoined;
use rekindle_types::dto::community_profile::ProfileField;
use rekindle_types::invite::InviteLink;
use rekindle_types::subscription_events::{MembershipEvent, SubscriptionEvent};

use super::HostGovernance;

/// One lock per community a join is in flight for (review RV7 M3): a
/// second join of it waits for the first and answers its membership.
#[derive(Default)]
pub(crate) struct JoinLocks(
    parking_lot::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
);

impl JoinLocks {
    pub(super) fn of(&self, community: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
        std::sync::Arc::clone(self.0.lock().entry(community.to_owned()).or_default())
    }
}

impl HostGovernance {
    /// Join the community `link` opens, to go by `display_name` there.
    ///
    /// # Errors
    /// The join stages failed (an expired, banned or full invite, the DHT),
    /// or storing the membership failed.
    pub(crate) async fn join(
        &self,
        link: &InviteLink,
        display_name: Option<&str>,
    ) -> Result<CommunityJoined, super::join_bootstrap::JoinFailure> {
        let id = link.anchor.as_str().to_owned();
        // Idempotent (RV4 review M1, RV7 M3): a join answered `Pending`,
        // repeated or concurrent (the lock holds the second until the first
        // is recorded) finds us a current member and answers it, and never
        // mints a second member record or `MemberJoined`. A member kicked or
        // banned is no current member, so it joins again.
        let lock = self.ctx.community_joins.of(&id);
        let _joining = lock.lock().await;
        if self
            .ctx
            .communities
            .map()
            .read()
            .get(&id)
            .is_some_and(|state| state.departing)
        {
            return Err("The previous leave is still completing.".to_owned().into());
        }
        if let Some(joined) = self.already_joined(&id).await {
            if let Some(name) = display_name {
                self.set_display_name(&id, ProfileField::Set(name.to_owned()))
                    .await?;
            }
            return Ok(joined);
        }
        let deadline =
            tokio::time::Instant::now() + rekindle_types::config::NETWORK_ANSWER_DEADLINE;
        let outcome = rekindle_governance_runtime::join_flow::run_join_stages(self, link)
            .await
            .map_err(|e| match e {
                // Our own walk refused the invite: the inviter's typed
                // reason, rendered as when the inviter refuses it.
                GovernanceRuntimeError::InviteRefused(reason) => {
                    super::join_bootstrap::JoinFailure::Refused(reason)
                }
                e => format!("community join failed: {e}").into(),
            })?;
        let slot_seed = hex::decode(&outcome.invite.slot_seed)
            .ok()
            .and_then(|b| <[u8; 32]>::try_from(b).ok());
        let pseudonym = outcome.identity.pseudo_hex.clone();
        let membership = rekindle_transport::session::CommunityMembership {
            anchor: id.clone(),
            pseudonym_key: pseudonym.clone(),
            slot_index: outcome.claimed.local_subkey,
            registry_key: outcome.claimed.registry_key.clone(),
            community_name: outcome.invite.community_name.clone(),
            slot_seed,
            segment_index: Some(outcome.claimed.segment_index),
            // No key yet: 0 is the sentinel for "no community key held",
            // never a generation (the genesis key is
            // `GENESIS_MEK_GENERATION`, 1). The key arrives through
            // `recover_behind_meks`; any "behind" test is
            // `local < governance.mek_generation` (review RV7 L1).
            mek_generation: 0,
        };
        let joined_at = self.ctx.clock.now_ms_i64();
        crate::host::session::record_membership(
            &self.ctx.session,
            &self.ctx.db,
            &self.ctx.vault,
            &self.ctx.communities,
            crate::host::session::NewMembership {
                membership,
                registry_keypair: None,
                member_record_owner: Some(outcome.member.owner_keypair.clone()),
                member_record: Some(outcome.member.record_key.clone()),
                member_hpke_secret: Some(outcome.member.hpke_secret.clone()),
                genesis_cert: Some(outcome.cert_bytes.clone()),
                joined_at,
            },
        )
        .map_err(|e| format!("community joined but not recorded: {e}"))?;
        self.begin_member_record(&id);
        self.supersede_own_removal(&id).await;
        // Joined from a hint: partial until the backfill rebuild holds the
        // cut (plan E3.2 S7c.8 (1)), marked before any op is stored so a
        // restart mid-backfill stays partial.
        if let Some(hint) = outcome.partial {
            use rekindle_governance_runtime::deps::GovernanceOpStore as _;
            self.set_governance_partial(&id, Some(hint))
                .await
                .map_err(|e| format!("community joined, partial flag not stored: {e}"))?;
        }
        self.open_gossip_mesh(&id);
        // `K_M(p)`, the card's HPKE secret and the row are durable: the
        // walked ops and our `MemberJoined` into the op store, the merge,
        // then `M` in §4.4's order.
        self.store_join_ops(&id, &outcome).await?;
        rekindle_governance_runtime::rebuild_governance(self, &id).await;
        self.mirror_own_chain(&id, &outcome, deadline).await?;
        let joined_queued = self
            .publish_joined_record(&id, &outcome, display_name, deadline)
            .await
            .map_err(|e| format!("community joined, member record not published: {e}"))?;
        self.store_own_member_row(&id, &pseudonym, joined_at)
            .await?;
        // Every later write of our card starts from what it says now.
        if let (Some(name), Some(me)) = (display_name, super::ops::pseudonym_of(&pseudonym)) {
            let card = CardText {
                display_name: Some(name.trim().to_owned()),
                ..CardText::default()
            };
            self.note_member_card_impl(&id, &me, card);
        }
        // Our `MemberJoined` is on `M` (or queued there): tell the inviter (it verifies and merges it), then continue
        // the walk from its frontier. The invite carries no community key
        // (D11): the inviter pushes it by `MekTransfer` once it merged our
        // `MemberJoined` (D16).
        // An inviter that answers and refuses holds our `MemberJoined`
        // invalid, as every member's merge will: the join is withdrawn
        // locally (the community forgotten, no `MemberLeft`: nothing of
        // ours is on the DAG to undo, plan SU1) and fails, never a
        // membership with no key.
        // An inviter that does not answer (away, no route) leaves the join
        // standing from the DHT; the exchange is then a `bootstrap` outbox
        // row, tried until a member answers, since no member learns of a
        // joiner it has not merged (`join_bootstrap`).
        let inviter_record = &outcome.invite.inviter_member_record;
        let route = self
            .inviter_route(&id, inviter_record)
            .await
            .unwrap_or_default();
        match self
            .bootstrap_exchange(&id, &route, inviter_record, &outcome.joined)
            .await
        {
            super::join_bootstrap::Exchange::Merged => self.announce_standing_join(&id, &outcome),
            super::join_bootstrap::Exchange::Refused(_) if self.join_confirmed(&id).await => {
                self.announce_standing_join(&id, &outcome);
            }
            super::join_bootstrap::Exchange::Refused(refused) => {
                tracing::warn!(community = %id, error = %refused, "join refused by the inviter, withdrawn");
                self.withdraw_locally(&id, super::HoldEnd::JoinRefusedAtOnce)
                    .await
                    .map_err(|e| {
                        format!("community join refused ({refused}), withdrawal failed: {e}")
                    })?;
                return Err(super::join_bootstrap::JoinFailure::Refused(refused));
            }
            super::join_bootstrap::Exchange::Unanswered(reason) => {
                tracing::info!(community = %id, %reason, "bootstrap exchange not answered");
                self.queue_bootstrap(&id, inviter_record, &outcome.joined)
                    .await;
                self.announce_standing_join(&id, &outcome);
            }
        }
        if let Err(error) = self.queue_join_inbox_locator(&id, &outcome).await {
            tracing::warn!(community = %id, %error, "durable join locator was not queued");
        }
        // The inviter's key drop (plan RV2d): the durable copy of our key,
        // watched until we hold one, whichever path brings it.
        self.arm_key_drop(&id, inviter_record).await;
        self.audit_joined(&id, &outcome.invite.community_name);
        // The joined community's records handed over as an unlock's stage
        // hands each one over (finding IB1): held, watched, and its loops
        // (the presence poll writing our row each minute, the keepalive)
        // started from that one place on both hosts.
        super::login_stage::hand_over(self, &id).await;
        // A join is the community's first load: catch up every member's
        // channel outbox (and each departed author's with a recorded head)
        // from our cursors, as an unlock's stage does (plan E3.3 "Cursor
        // and authors"). The ring and the hints carry only what is written
        // from now on, and a departed author is on neither.
        self.spawn_outbox_catchup(&id);
        tracing::info!(community = %id, "joined community");
        // Every join's arrival event, from this one path (lead decision
        // (41)): a join from a link and a co-creator's `CreatorJoin` both
        // come here, so every frontend's community list hears both alike,
        // as `origin::seed_community`'s `CommunityCreated` serves every
        // create, direct or co-created.
        self.emit_event_impl(
            &rekindle_governance_runtime::event::GovernanceRuntimeEvent::CommunityJoined {
                community_id: id.clone(),
                name: outcome.invite.community_name.clone(),
            },
        );
        // A withdrawal of an earlier join of this community is over: no
        // window opened from now on shows it on the new membership.
        crate::host::join_withdrawal::dismiss(&self.ctx, &id);
        // Our own join, published once whichever path it took: the
        // activity feed folds it (lead decision (51)).
        self.ctx
            .publish_event(SubscriptionEvent::Membership(MembershipEvent::SelfJoined {
                community: id.clone(),
                name: outcome.invite.community_name.clone(),
            }));
        // Our `MemberJoined` not on `M` yet is a pending success: applied,
        // gossiped and queued, and the outbox lands it (S6b).
        Ok(CommunityJoined {
            anchor: id,
            name: outcome.invite.community_name.clone(),
            segment: outcome.claimed.segment_index,
            slot: outcome.claimed.local_subkey,
            known_members: u32::try_from(outcome.initial_presence.known_members.len())
                .unwrap_or(u32::MAX),
            pending: joined_queued,
        })
    }

    /// Our membership of `id` when the merged state shows us a current
    /// member (in `members`, not `removed` or banned): its stored state,
    /// pending while our own `MemberJoined` is still queued on the
    /// governance-op stream (review RV7 M3).
    async fn already_joined(&self, id: &str) -> Option<CommunityJoined> {
        let (joined, mine) = {
            let map = self.ctx.communities.map().read();
            let community = map.get(id)?;
            let gov = community.governance_state.as_ref()?;
            let mine = community
                .my_pseudonym_key
                .as_deref()
                .and_then(super::ops::pseudonym_of)?;
            let current = gov.members.contains_key(&mine)
                && !gov.removed.contains_key(&mine)
                && !gov.bans.contains(&mine);
            if !current {
                return None;
            }
            let joined = CommunityJoined {
                anchor: id.to_owned(),
                name: community.name.clone(),
                segment: community.my_segment_index.unwrap_or_default(),
                slot: community.my_subkey_index.unwrap_or_default(),
                known_members: u32::try_from(community.members.len()).unwrap_or(u32::MAX),
                pending: false,
            };
            (joined, mine)
        };
        let pending = self.member_joined_queued(id, &mine).await;
        Some(CommunityJoined { pending, ..joined })
    }

    /// Whether our own latest `MemberJoined` of `id` is still queued.
    async fn member_joined_queued(
        &self,
        id: &str,
        mine: &rekindle_types::id::PseudonymKey,
    ) -> bool {
        let Some(op) = self.latest_own_joined(id, mine).await else {
            return false;
        };
        let Some(ops) = self.ctx.outbox.governance_ops() else {
            return false;
        };
        ops.is_queued(&hex::encode(op.hash().0))
            .await
            .unwrap_or(false)
    }

    /// Our latest held `MemberJoined` of `id` (`mine` is our pseudonym).
    pub(crate) async fn latest_own_joined(
        &self,
        id: &str,
        mine: &rekindle_types::id::PseudonymKey,
    ) -> Option<rekindle_governance::op::VerifiedOp> {
        let held = self.governance_ops_impl(id).await.ok()?;
        let set = rekindle_governance_runtime::op_log::verify_held_with(self, id, &held);
        set.ops
            .into_iter()
            .filter(|op| {
                op.author() == mine
                    && matches!(
                        op.body(),
                        rekindle_types::governance::GovernanceEntry::MemberJoined { .. }
                    )
            })
            .max_by_key(rekindle_governance::op::VerifiedOp::lamport)
    }

    async fn queue_join_inbox_locator(
        &self,
        community: &str,
        outcome: &rekindle_governance_runtime::join_flow::JoinStagesOutcome,
    ) -> Result<(), String> {
        use rekindle_codec::{
            governance_op::{read_op, ReadOp},
            join_locator::JoinLocator,
        };
        use rekindle_types::{
            governance::{GovernanceEntry, OpRef},
            key_format,
        };

        let Some(capability) = outcome.invite.join_inbox.clone() else {
            return Ok(());
        };
        let joined = &outcome.joined;
        let ReadOp::Known(decoded) = read_op(&joined.encoded).map_err(|e| e.to_string())? else {
            return Err("unreadable MemberJoined".into());
        };
        let GovernanceEntry::MemberJoined {
            invite_proof: Some(proof),
            ..
        } = decoded.op.body
        else {
            return Err("the join's op has no invite proof".into());
        };
        let (&invite_id, invite) = outcome
            .gov_state
            .invites
            .iter()
            .find(|(_, invite)| invite.code_hash == proof.code_hash)
            .ok_or("join invite not in merged state")?;
        if u32::from(capability.slots) != invite.max_uses {
            return Err("slot count does not match the invite".into());
        }
        let inviter = key_format::pseudonym_hex(&outcome.invite.inviter_pseudonym)
            .map_err(|e| e.to_string())?
            .to_bytes();
        let locator = JoinLocator {
            joined_op: OpRef {
                op_hash: joined.hash,
                author: joined.author.clone(),
                author_record: joined.author_record.clone(),
                author_seq: joined.seq,
                device_key: joined.device_key,
            },
        };
        let sealed = locator
            .seal(&inviter, &invite_id)
            .map_err(|e| e.to_string())?;
        self.ctx
            .outbox
            .queue_join_inbox(
                community,
                capability,
                locator.joined_op,
                sealed,
                invite.expires_at,
            )
            .await
            .map_err(|e| format!("join locator in {community}: {e}"))
    }

    /// Our `M` in §4.4's order: the card (`M`/0), our `MemberJoined` on
    /// `M`/2 with `M`/3 after it (the governance-op stream's send), then
    /// the beat (`M`/1). `true`: the `MemberJoined` is pending (its first
    /// attempt did not land within `GOVERNANCE_ANSWER_BOUND`) and stays
    /// queued; the beat is written regardless.
    async fn publish_joined_record(
        &self,
        community: &str,
        outcome: &rekindle_governance_runtime::join_flow::JoinStagesOutcome,
        display_name: Option<&str>,
        deadline: tokio::time::Instant,
    ) -> Result<bool, String> {
        use rekindle_governance_runtime::deps::GovernanceRuntimeDeps as _;
        use rekindle_governance_runtime::member_card::{publish_own_record, OwnProfile, OwnRecord};
        let port = self.record_port().map_err(|e| e.to_string())?;
        let own = OwnRecord {
            community_id: community,
            record: &outcome.member.record_key,
            writer: &outcome.member.owner_keypair,
            pseudonym: &outcome.identity.pseudonym_signing,
        };
        let profile = OwnProfile {
            display_name: display_name.map(|name| name.trim().to_owned()),
            status: self.identity_status(),
            beat_seq: self
                .next_beat_seq(community)
                .await
                .map_err(|e| format!("beat seq: {e}"))?,
            now_ms: self.ctx.clock.now_ms(),
            route: self.our_route_blob_impl(),
        };
        let queued = std::sync::atomic::AtomicBool::new(false);
        let publish_ops = async {
            let published = match self
                .publish_governance_op(
                    community,
                    outcome.joined.encoded.clone(),
                    rekindle_governance_runtime::OpLanding::FirstAttempt,
                )
                .await
            {
                Ok(publication) => publication.landed().await,
                Err(error) => Err(error),
            };
            match published {
                Ok(rekindle_governance_runtime::OpOutcome::Landed) => Ok(()),
                // The outbox answers landed or queued; a held write is the
                // write path's answer, never the publication's.
                Ok(
                    rekindle_governance_runtime::OpOutcome::Pending
                    | rekindle_governance_runtime::OpOutcome::Held { .. },
                ) => {
                    queued.store(true, std::sync::atomic::Ordering::Relaxed);
                    Ok(())
                }
                Err(e) => Err(format!("MemberJoined not published: {e}")),
            }
        };
        publish_own_record(
            &*port,
            &own,
            &profile,
            &outcome.member.hpke_secret,
            publish_ops,
            deadline,
        )
        .await?;
        self.finish_member_record(community, own.record, &profile.route);
        Ok(queued.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// A re-join (our `MemberJoined` is a later op of our device key's
    /// chain, after our departure): our earlier ops of that chain
    /// (`op_log::earlier_chain`), walked from the inviter's frontier,
    /// go first on the fresh member record, so it holds our whole chain at
    /// chain seq `op.seq + 1`, where an `OpRef` locates every op
    /// (`fetch_governance_op_impl`), the re-join's `MemberJoined` included.
    ///
    /// Our ops' rows still queued for the record this re-join replaced are
    /// then settled ([`GovernanceOps::settle_mirrored`](crate::host::adapters::outbox::GovernanceOps::settle_mirrored)).
    ///
    /// # Errors
    /// An earlier op of ours was not walked, a DHT write failed, or the
    /// outbox did not settle the rows.
    async fn mirror_own_chain(
        &self,
        community: &str,
        outcome: &rekindle_governance_runtime::join_flow::JoinStagesOutcome,
        deadline: tokio::time::Instant,
    ) -> Result<(), String> {
        let joined = &outcome.joined;
        if joined.seq == 0 {
            return Ok(());
        }
        // Our chain is the chain of the device key that signed the
        // re-join (ADR 0022 rule 1), the one `build_op` numbers our seqs
        // in: never the ops of our other devices under the same `p`.
        let own = rekindle_governance_runtime::op_log::earlier_chain(&outcome.walked, joined)
            .ok_or_else(|| {
                "community re-join failed: our earlier ops are not all readable".to_string()
            })?;
        let entries: Vec<Vec<u8>> = own.iter().map(|op| op.encoded.clone()).collect();
        use rekindle_governance_runtime::deps::GovernanceRuntimeDeps as _;
        let port = self.record_port().map_err(|e| e.to_string())?;
        let pages = rekindle_governance_runtime::join_flow::write_mirrored_log(
            &*port,
            &outcome.member,
            &entries,
            deadline,
        )
        .await
        .map_err(|e| format!("community re-join failed, op log not written: {e}"))?;
        for page in pages {
            self.ctx.communities.note_own_op_page(community, &page);
        }
        // Rows of these ops still queued were aimed at the record this
        // re-join replaced, and can never land there: the ops are on the
        // fresh record now, so their rows settle (D22).
        let ops = (self.ctx.outbox.governance_ops())
            .ok_or("community re-join failed: the outbox is not running")?;
        let hashes: Vec<String> = own.iter().map(|op| hex::encode(op.hash.0)).collect();
        let settled = ops
            .settle_mirrored(community, &hashes)
            .await
            .map_err(|e| format!("community re-join failed, queued ops not settled: {e}"))?;
        tracing::debug!(
            community,
            settled,
            "re-join: queued ops on the replaced record settled"
        );
        Ok(())
    }

    /// Our join stands (the inviter admitted it, or nobody answered and it
    /// stands from the DHT, ADR 0011 "Join"): our `MemberJoined` gossiped
    /// to the mesh, and our announcement after its settle. Never before
    /// the bootstrap verdict: a join the inviter refuses is withdrawn and
    /// leaves nothing on the mesh (finding F6).
    fn announce_standing_join(
        &self,
        community: &str,
        outcome: &rekindle_governance_runtime::join_flow::JoinStagesOutcome,
    ) {
        self.gossip_op(community, outcome.joined.encoded.clone());
        self.announce_join(community);
    }

    async fn store_join_ops(
        &self,
        community: &str,
        outcome: &rekindle_governance_runtime::join_flow::JoinStagesOutcome,
    ) -> Result<(), String> {
        use rekindle_governance_runtime::deps::GovernanceOpStore as _;
        for op in &outcome.walked {
            self.store_governance_op(community, op)
                .await
                .map_err(|e| format!("community joined, op not stored: {e}"))?;
        }
        // Our `MemberJoined` is the op our own signer just made: stored
        // `signed_here` (plan E3.2 S7d-keys.3), so the unlock barrier reads
        // it as our signed head, never as a restore of a lost log (.8).
        self.store_signed_governance_op(community, &outcome.joined)
            .await
            .map_err(|e| format!("community joined, op not stored: {e}"))
    }

    async fn store_own_member_row(
        &self,
        community: &str,
        pseudonym: &str,
        joined_at: i64,
    ) -> Result<(), String> {
        let owner = self
            .ctx
            .require_owner()
            .map_err(|_| "no identity is unlocked")?;
        // Our row names nobody (plan E3.4 S6): our name in a community is
        // our card's, cached when read back; the identity's never reaches one.
        let db = self.ctx.db.current().map_err(|e| e.to_string())?;
        let (cid, pk) = (community.to_owned(), pseudonym.to_owned());
        db.call(move |conn| {
            rekindle_db::repo::members::insert_if_absent(conn, &owner, &cid, &pk, joined_at)
        })
        .await
        .map_err(|e| format!("community joined, member row not stored: {e}"))
    }

    fn audit_joined(&self, community: &str, name: &str) {
        let (Ok(owner), Ok(db)) = (self.ctx.require_owner(), self.ctx.db.current()) else {
            return;
        };
        crate::host::audit::append(
            &self.ctx.audit_chain,
            &db,
            &self.ctx.vault,
            &owner,
            rekindle_audit::AuditKind::ChannelJoined,
            serde_json::json!({ "community_id": community, "community_name": name }),
            self.ctx.clock.now_ms_i64(),
        );
    }
}

#[cfg(test)]
#[path = "join_tests.rs"]
mod tests;
