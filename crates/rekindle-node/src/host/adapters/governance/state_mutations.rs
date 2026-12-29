//! Write paths into daemon state.
//!
//! Split by where the write lands:
//!
//! - Runtime-only (cached governance state, open records, overflow
//!   chain) goes to [`crate::host::community::store`] and is not
//!   persisted — it is rebuilt from the DHT.
//! - Membership changes go to the identity's stores and its session
//!   projection through `host::session` (plan D1), because losing them
//!   means losing the slot.

use rekindle_governance::diff::GovernanceDiff;
use rekindle_governance::state::GovernanceState;
use rekindle_governance_runtime::deps::CommunityInsert;
use rekindle_transport::session::CommunityMembership as SessionMembership;

use super::HostGovernance;

/// How long a raised key generation waits for the rotator's push before
/// the member asks for the key itself: one push's `app_call` round trip
/// and its install, with room.
const KEY_PUSH_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether merging `next` over `prev` raises the community key's
/// generation, the trigger of item 1c's repair. The first projection of a
/// community (`prev` absent: the unlock's load or a join) is not one: the
/// login catch-up asks for a key behind, and a joiner's first key is the
/// inviter's push (D16).
pub(crate) fn raises_key_generation(
    prev: Option<&GovernanceState>,
    next: &GovernanceState,
) -> bool {
    prev.is_some_and(|prev| prev.mek_generation < next.mek_generation)
}

/// Whether merging `next` over `prev` creates a channel: an outbox entry
/// of it read before the merge passed with no channel to map to
/// (`channel::outbox_unmapped`).
pub(crate) fn creates_channel(prev: Option<&GovernanceState>, next: &GovernanceState) -> bool {
    (next.channels.keys()).any(|id| prev.is_none_or(|prev| !prev.channels.contains_key(id)))
}

impl HostGovernance {
    pub(super) fn set_governance_state_impl(&self, community_id: &str, state: GovernanceState) {
        // Store each merged channel's row before the state lands.
        crate::host::session::record_channels(
            &self.ctx.session,
            &self.ctx.db,
            community_id,
            &state,
        );
        let me = (self.ctx.communities.map().read().get(community_id))
            .and_then(|c| c.my_pseudonym_key.clone());
        let removal = me
            .as_ref()
            .and_then(|me| crate::host::community::OwnRemoval::of(&state, me));
        // The membership verdicts against the state last projected, read
        // before this one replaces it and published once it is in place.
        let me = me.and_then(|hex| {
            (hex::decode(hex).ok()?.try_into().ok()).map(rekindle_types::id::PseudonymKey)
        });
        let prev = self.ctx.communities.governance_state(community_id);
        let diff = prev.as_ref().map(|prev| prev.diff(&state));
        let transitions = self.member_transitions_of(community_id, diff.as_ref(), me.as_ref());
        let merged_joins = me.as_ref().and_then(|me| {
            super::joiner_key::joins_on_own_invites(prev.as_ref(), &state, diff.as_ref(), me)
        });
        let bans_changed = diff.as_ref().is_some_and(GovernanceDiff::bans_changed);
        let archives = prev.as_ref().map_or_else(Vec::new, |prev| {
            super::thread_events::thread_archive_transitions(prev, &state)
        });
        let raised = raises_key_generation(prev.as_ref(), &state);
        let departed_outboxes = new_outbox_heads(prev.as_ref(), &state);
        let rejudged = departed_authors(prev.as_ref(), &state, me.as_ref());
        let stream_created = creates_channel(prev.as_ref(), &state)
            || state.threads.keys().any(|id| {
                prev.as_ref()
                    .is_none_or(|prev| !prev.threads.contains_key(id))
            });
        let now_secs = self.ctx.clock.now_secs();
        let me_hex = (self.ctx.communities.map().read().get(community_id))
            .and_then(|c| c.my_pseudonym_key.clone())
            .unwrap_or_default();
        let view_gained = super::view_gain::view_gained(prev.as_ref(), &state, &me_hex, now_secs);
        let permissions =
            (prev.as_ref().zip(diff.as_ref())).map_or_else(Default::default, |(prev, diff)| {
                super::permission_events::permission_transitions(prev, &state, diff, now_secs)
            });
        let devices_changed = prev
            .as_ref()
            .is_some_and(|previous| previous.devices != state.devices);
        let previous_device_record = self
            .own_record_keys(community_id)
            .ok()
            .map(|keys| keys.record);
        let previous_route = self
            .own_route_keys(community_id)
            .ok()
            .map(|keys| keys.record);
        let (projected, held) =
            self.ctx
                .communities
                .project_governance(community_id, state, now_secs);
        self.update_publication_binding(community_id, previous_device_record.as_deref());
        self.update_route_publication(community_id, previous_route.as_deref());
        if devices_changed {
            crate::host::adapters::presence::view::retain_effective_beats(&self.ctx, community_id);
        }
        self.store_held_threads(community_id, &held, now_secs);
        self.refresh_files(community_id);
        if let Some(shell) = &self.ctx.shell {
            shell.on_governance_projected(community_id, &projected);
        }
        if let Some(joins) = merged_joins {
            self.queue_keys_for_merged_joins(community_id, joins);
        }
        self.rotate_for_departures(community_id, &transitions, me.as_ref());
        self.publish_member_transitions(transitions);
        if let Some(diff) = &diff {
            self.publish_table_changes(community_id, diff);
        }
        if bans_changed {
            self.publish_bans_changed(community_id);
        }
        self.publish_thread_creations(community_id, prev.as_ref());
        self.publish_thread_archive_changes(community_id, archives);
        if !permissions.is_empty() {
            self.publish_permission_transitions(community_id, permissions);
        }
        match removal {
            Some(removal) => self.on_own_removal(community_id, &removal),
            None => self.on_not_removed(community_id),
        }
        if raised {
            self.repair_after_grace(community_id);
        }
        self.read_departed_outboxes(community_id, departed_outboxes);
        self.rejudge_departed_posts(community_id, rejudged);
        self.reread_pending_post_cuts(community_id);
        if stream_created {
            self.spawn_outbox_reread_unmapped(community_id);
        }
        if view_gained {
            self.spawn_outbox_reread(community_id);
        }
    }

    fn reread_pending_post_cuts(&self, community_id: &str) {
        let (Ok(owner), Ok(db)) = (self.ctx.require_owner(), self.ctx.db.current()) else {
            return;
        };
        let host = self.clone();
        let community = community_id.to_owned();
        rekindle_governance_runtime::deps::GovernanceRuntimeDeps::scope(self).spawn_or_drop(
            "pending post cuts",
            async move {
                let query = community.clone();
                let records = db
                    .call(move |conn| {
                        rekindle_db::repo::messages::channel_admission::pending_records(
                            conn, &owner, &query,
                        )
                    })
                    .await;
                match records {
                    Ok(records) => {
                        for record in records {
                            host.read_channel_outbox(&community, &record).await;
                        }
                    }
                    Err(error) => tracing::warn!(%error, community, "pending post cuts not read"),
                }
            },
        );
    }

    /// A merged departure recorded a new head of the member's channel
    /// outbox (plan E3.3): read the outbox once, so what it holds at or
    /// below the head reaches us. A departed author's own hint is dropped
    /// (a hint's relayer must be a member) and the watch ring holds only
    /// members, so a post the member appended while cut off from us and
    /// before its departure is otherwise never read; the head itself names
    /// the chain seq to read to.
    fn read_departed_outboxes(&self, community_id: &str, records: Vec<String>) {
        if records.is_empty() {
            return;
        }
        let host = self.clone();
        let community = community_id.to_string();
        rekindle_governance_runtime::deps::GovernanceRuntimeDeps::scope(self).spawn_or_drop(
            "departed channel outboxes read",
            async move {
                for record in records {
                    host.read_channel_outbox(&community, &record).await;
                }
            },
        );
    }

    /// Judge again what we stored of each of `authors`, departed in the
    /// state just projected (`channel/departed_posts.rs`): a post read
    /// from its outbox before the departure merged here was stored, and it
    /// is dropped when it stands past the departure's head.
    fn rejudge_departed_posts(
        &self,
        community_id: &str,
        authors: Vec<rekindle_types::id::PseudonymKey>,
    ) {
        if authors.is_empty() {
            return;
        }
        let host = self.clone();
        let community = community_id.to_string();
        rekindle_governance_runtime::deps::GovernanceRuntimeDeps::scope(self).spawn_or_drop(
            "departed authors' posts judged again",
            async move {
                let channel = crate::host::adapters::channel::HostChannel::of_governance(&host);
                for author in authors {
                    channel
                        .drop_posts_past_departure(&community, &author)
                        .await;
                }
            },
        );
    }

    /// A merge raised the community key's generation (a
    /// `MEKGenerationBump`, plan E3.2 S7m item 1c): once the rotator's own
    /// push has had [`KEY_PUSH_GRACE`] to land, ask for the key if we still
    /// hold it behind. The sync tick keeps asking after that.
    fn repair_after_grace(&self, community_id: &str) {
        let host = self.clone();
        let community = community_id.to_string();
        rekindle_governance_runtime::deps::GovernanceRuntimeDeps::scope(self).spawn_or_drop(
            "community key repair",
            async move {
                tokio::time::sleep(KEY_PUSH_GRACE).await;
                host.repair_behind_mek(&community);
            },
        );
    }

    /// The files domain's effects of a projection (plan E3.1 E3f), on both
    /// modes: the cache's pinned set follows the merged
    /// `pinned_attachments`, and the expression assets the merge names that
    /// we lack are fetched under the session scope.
    fn refresh_files(&self, community_id: &str) {
        let files = crate::host::adapters::files::HostFiles::new(self.clone());
        rekindle_files::sync_pinned_from_governance(&files, community_id);
        let community = community_id.to_string();
        rekindle_governance_runtime::deps::GovernanceRuntimeDeps::scope(self).spawn_or_drop(
            "eager expression cache",
            async move {
                files.eager_fetch(&community).await;
            },
        );
    }

    /// Keep the threads newly held at receipt, so the unlock loader holds
    /// them again after a restart instead of re-merging them in.
    fn store_held_threads(
        &self,
        community_id: &str,
        held: &[rekindle_types::id::ThreadId],
        now_secs: u64,
    ) {
        if held.is_empty() {
            return;
        }
        let Some(owner) = self
            .ctx
            .session
            .read()
            .as_ref()
            .map(|s| s.identity.public_key_hex.clone())
        else {
            return;
        };
        let Ok(db) = self.ctx.db.current() else {
            return;
        };
        let community = community_id.to_string();
        let ids: Vec<String> = held.iter().map(|id| hex::encode(id.0)).collect();
        db.fire("held threads", move |conn| {
            rekindle_db::repo::held_threads::hold(conn, &owner, &community, &ids, now_secs)
        });
    }

    /// Record a freshly created community (origin flow).
    ///
    /// Stores the membership with the origin's owner keypairs and seeds
    /// the runtime cache with the genesis governance state, so the very
    /// first read after creation does not have to go back to the DHT.
    pub(super) fn insert_community_impl(&self, community: CommunityInsert) {
        let slot_seed = hex::decode(&community.slot_seed_hex)
            .ok()
            .and_then(|b| <[u8; 32]>::try_from(b).ok());
        let membership = SessionMembership {
            anchor: community.id.clone(),
            pseudonym_key: community.my_pseudonym_hex.clone(),
            registry_key: community.registry_key.clone(),
            // Origin always takes slot 0 of the genesis segment.
            slot_index: 0,
            community_name: community.name.clone(),
            slot_seed,
            segment_index: Some(0),
            mek_generation: community.mek.generation,
        };
        // The registry keypair grants no writer slot under `o_cnt: 0`, but
        // it is the registry's owner credential; `K_M(p)` is our member
        // record's writer, stored before the row (D1). The anchor's `K_A`
        // was discarded after its one write.
        let recorded = crate::host::session::record_membership(
            &self.ctx.session,
            &self.ctx.db,
            &self.ctx.vault,
            &self.ctx.communities,
            crate::host::session::NewMembership {
                membership,
                registry_keypair: community.registry_owner_keypair,
                member_record: Some(community.member_record.clone()),
                member_record_owner: Some(community.member_record_owner_keypair),
                member_hpke_secret: Some(community.member_hpke_secret),
                genesis_cert: Some(community.genesis_cert),
                joined_at: self.ctx.clock.now_ms_i64(),
            },
        );
        if let Err(e) = recorded {
            tracing::error!(error = %e, community = %community.id, "created community not recorded");
            return;
        }
        self.begin_member_record(&community.id);
        self.open_gossip_mesh(&community.id);
        self.install_created(&super::state_builder::CreatedCommunity {
            id: &community.id,
            anchor: &community.id,
            registry_key: &community.registry_key,
            slot_keypair: &community.slot_keypair,
            my_pseudonym_hex: &community.my_pseudonym_hex,
        });
        self.set_governance_state_impl(&community.id, community.governance_state);
        self.insert_community_mek_impl(&community.id, &community.mek);
    }

    /// Our next beat `seq` in `community_id` (`communities.beat_seq`).
    pub(super) async fn next_beat_seq_impl(
        &self,
        community_id: &str,
    ) -> Result<u64, rekindle_governance_runtime::GovernanceRuntimeError> {
        crate::host::session::next_beat_seq(&self.ctx.session, &self.ctx.db, community_id)
            .await
            .map_err(rekindle_governance_runtime::GovernanceRuntimeError::Adapter)
    }

    pub(super) fn register_governance_overflow_keys_impl(
        &self,
        community_id: &str,
        keys: &[String],
    ) {
        self.ctx
            .communities
            .register_overflow_keys(community_id, keys);
    }

    /// Apply state recovered from the registry for the logged-in user:
    /// adopt the slot index the DHT knows for us. Our role ids are the
    /// merged role assignments, which the projection lays down.
    pub(super) fn apply_recovered_member_state_impl(&self, community_id: &str, subkey_index: u32) {
        crate::host::session::update_slot(
            &self.ctx.session,
            &self.ctx.db,
            &self.ctx.communities,
            community_id,
            subkey_index,
        );
    }

    /// Derive and keep our slot keypair once the seed and our slot index are
    /// both known (a registry scan can recover the index after the join):
    /// the channel, files and presence writers read it from the store.
    pub(super) fn try_derive_slot_keypair_impl(&self, community_id: &str) {
        let mut map = self.ctx.communities.map().write();
        let Some(cs) = map.get_mut(community_id) else {
            return;
        };
        if cs.slot_keypair.is_some() {
            return;
        }
        let (Some(seed_hex), Some(index)) = (cs.slot_seed.as_deref(), cs.my_subkey_index) else {
            return;
        };
        let Some(seed) = hex::decode(seed_hex)
            .ok()
            .and_then(|b| <[u8; 32]>::try_from(b).ok())
        else {
            tracing::warn!(community = %community_id, "stored slot seed is not 32 bytes");
            return;
        };
        match rekindle_secrets::derive::derive_slot_keypair(&seed, index) {
            Ok(key) => {
                cs.slot_keypair = Some(rekindle_crypto::keypair_text::keypair_text_from_signing(
                    &key,
                ));
            }
            Err(e) => {
                tracing::warn!(community = %community_id, error = %e, "slot keypair not derived");
            }
        }
    }
}

/// The authors whose stored posts this projection judges again, in key
/// order (the reads they start run in it, C9.2): each author but us that
/// `state` holds departed and `prev` did not. On a community's first
/// projection since unlock (`prev` absent) that is every departed author,
/// so a drop a restart cut short after its merge is made then.
fn departed_authors(
    prev: Option<&GovernanceState>,
    state: &GovernanceState,
    me: Option<&rekindle_types::id::PseudonymKey>,
) -> Vec<rekindle_types::id::PseudonymKey> {
    (state.bans.iter())
        .chain(state.removed.keys())
        .chain(state.op_log_records.keys())
        .filter(|author| state.is_departed(author) && Some(*author) != me)
        .filter(|author| prev.is_none_or(|prev| !prev.is_departed(author)))
        .map(|author| author.0)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(rekindle_types::id::PseudonymKey)
        .collect()
}

/// The member records whose channel outbox a departure in `state` heads
/// and `prev` did not (plan E3.3), in record order (the reads they start
/// run in it, C9.2).
fn new_outbox_heads(
    prev: Option<&rekindle_governance::state::GovernanceState>,
    state: &rekindle_governance::state::GovernanceState,
) -> Vec<String> {
    (state.departed_heads.iter())
        .filter_map(|(author, heads)| {
            let record = state.op_log_records.get(author)?;
            let now = heads.get(record)?;
            let before = prev
                .and_then(|p| p.departed_heads.get(author))
                .and_then(|h| h.get(record));
            (before != Some(now)).then(|| record.clone())
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}
