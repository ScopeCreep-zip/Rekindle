//! The bootstrap exchange (plan E3.2 join step 5, ADR 0011 "Join"): our
//! `MemberJoined` handed to the inviter by `BootstrapRequest @42`, which
//! verifies, stores and merges it, answers its frontier and pushes the
//! community key (D16). The join itself stands from the DHT; the exchange
//! is how a member first learns of it when no member was online to take
//! its gossip: every member's sweep and ring read only records the member
//! already knows (`rekindle_governance_runtime::anti_entropy`,
//! `watch_ring`), and no record a member reads names a joiner it has not
//! merged. So an exchange the inviter did not answer is a `bootstrap`
//! outbox row (D22), tried again until a peer confirms the join
//! (`crate::host::adapters::outbox::bootstrap`); once one member merged
//! the op, its frontier cites it and every other member's sweep finds it.

use rekindle_governance_runtime::op_log::HeldOp;
use rekindle_governance_runtime::{BootstrapJoiner, GovernanceRuntimeError};
use rekindle_types::governance::OpRef;
use rekindle_types::id::PseudonymKey;
use rekindle_types::join_refusal::JoinRefusal;

use super::HostGovernance;

/// Why a join did not run (ADR 0019's outcome rule): the inviter's typed
/// refusal, which the frontends render as told, or a failure.
#[derive(Debug)]
pub(crate) enum JoinFailure {
    Refused(JoinRefusal),
    Failed(String),
}

impl From<String> for JoinFailure {
    fn from(e: String) -> Self {
        Self::Failed(e)
    }
}

/// How one bootstrap exchange ended.
pub(crate) enum Exchange {
    /// A member answered our `MemberJoined` with its frontier; the ops our
    /// walk from it found are stored and the community rebuilt.
    Merged,
    /// The inviter answered and refused it, and why: every member's merge
    /// holds it invalid.
    Refused(JoinRefusal),
    /// Nobody answered (the inviter is away, holds no route, answered
    /// `RETRY_LATER` past its deadline, or was partial and no member
    /// answered): the join stands from the DHT and the exchange is tried
    /// again.
    Unanswered(String),
}

impl HostGovernance {
    /// A delivered community key is evidence that a peer admitted our
    /// membership, including when the key arrived by catch-up.
    pub(super) fn confirm_join_with_key(&self, community: &str) {
        let record = (self.ctx.communities.map().read().get(community))
            .filter(|state| !state.departing && state.own_removal.is_none())
            .and_then(|state| state.my_member_record.clone());
        let (Some(record), Some((owner, db))) = (record, self.owner_and_db()) else {
            return;
        };
        let id = community.to_owned();
        db.fire("confirm join with community key", move |conn| {
            rekindle_db::repo::communities::join::confirm(conn, &owner, &id, &record)
        });
    }

    /// A bootstrap reply can arrive after catch-up confirmed the join.
    pub(crate) async fn join_confirmed(&self, community: &str) -> bool {
        let Some((owner, db)) = self.owner_and_db() else {
            return false;
        };
        let id = community.to_owned();
        match db
            .call(move |conn| rekindle_db::repo::communities::join::confirmed(conn, &owner, &id))
            .await
        {
            Ok(confirmed) => confirmed,
            Err(error) => {
                tracing::warn!(community, %error, "join confirmation not read");
                false
            }
        }
    }

    /// Do we hold `community`, not removed from it (plan E3.2 S9: a removed
    /// member announces nothing)?
    pub(crate) fn holds_community(&self, community: &str) -> bool {
        self.ctx
            .communities
            .map()
            .read()
            .get(community)
            .is_some_and(|c| !c.departing && c.own_removal.is_none())
    }

    /// Every community we hold and were not removed from: those whose
    /// `bootstrap` row an unlock re-drives.
    pub(crate) fn held_communities(&self) -> Vec<String> {
        (self.ctx.communities.map().read())
            .iter()
            .filter(|(_, c)| !c.departing && c.own_removal.is_none())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The inviter answered a retried exchange and refused our
    /// `MemberJoined` `refused_hash`: withdraw the join as the join itself
    /// does when it is refused at once. An ended membership has no join
    /// left to withdraw.
    ///
    /// Under the community's join lock, as a join runs: a re-join waits for
    /// the withdrawal, and a withdrawal after a re-join finds its
    /// `MemberJoined` superseded and leaves nothing (the leave forgot the
    /// re-joined community under the re-join's feet).
    pub(crate) async fn withdraw_refused_join(
        &self,
        community: &str,
        refused_hash: &[u8; 32],
        refused: &JoinRefusal,
    ) {
        let lock = self.ctx.community_joins.of(community);
        let _joining = lock.lock().await;
        if !self.holds_community(community) {
            return;
        }
        let mine = (self.ctx.communities.map().read())
            .get(community)
            .and_then(|c| {
                c.my_pseudonym_key
                    .as_deref()
                    .and_then(super::ops::pseudonym_of)
            });
        let Some(mine) = mine else {
            return;
        };
        if self
            .latest_own_joined(community, &mine)
            .await
            .map(|op| op.hash().0)
            != Some(*refused_hash)
        {
            tracing::info!(
                community,
                "refused join superseded by a later one: not withdrawn"
            );
            return;
        }
        if self.join_confirmed(community).await {
            return;
        }
        // The community as this user holds it now, before the refusal is
        // applied (defect 160): the withdrawal carries it, so a window that
        // never read the community's row lays it out as it was.
        if let Some(held) = self.withdrawn_view(community).await {
            self.ctx.communities.keep_withdrawn(community, held);
        }
        // Every frontend hears why the community it held is gone (ADR 0019's
        // outcome rule): the withdrawal's drop of the store entry publishes
        // `JoinWithdrawn` and nothing else (`HoldEnd::JoinWithdrawn`).
        if let Err(error) = self
            .withdraw_locally(
                community,
                super::HoldEnd::JoinWithdrawn(*refused, *refused_hash),
            )
            .await
        {
            self.ctx.communities.take_withdrawn(community);
            tracing::warn!(community, %error, "refused join not withdrawn");
        } else {
            tracing::info!(community, reason = %refused, "refused join withdrawn");
        }
    }

    /// `community` as this user holds it now: its window's view and its
    /// member list (`community_views`, `community_members`), or none when
    /// the Host lists no view of it. A member list that cannot be read is
    /// left empty, with a category-only warning.
    pub(crate) async fn withdrawn_view(
        &self,
        community: &str,
    ) -> Option<rekindle_types::dto::community::WithdrawnCommunity> {
        let view = (self.community_views().await)
            .into_iter()
            .find(|view| view.id == community)?;
        let members = self.community_members(community).await.unwrap_or_else(|_| {
            tracing::warn!("a withdrawn community's member list was not read");
            Vec::new()
        });
        Some(rekindle_types::dto::community::WithdrawnCommunity { view, members })
    }

    /// The inviter's pseudonym: the member whose record is `inviter_record`
    /// in the merged state.
    fn inviter_of(&self, community: &str, inviter_record: &str) -> Option<PseudonymKey> {
        self.author_of_record(community, inviter_record)
    }

    /// The inviter's current route from its `M`/6 (forced: it changes when
    /// the inviter comes back); `None` while it holds none or it does not
    /// verify.
    pub(crate) async fn inviter_route(
        &self,
        community: &str,
        inviter_record: &str,
    ) -> Option<Vec<u8>> {
        let inviter = self.inviter_of(community, inviter_record)?;
        self.read_inviter_device_route(community, &inviter, inviter_record)
            .await
    }

    /// One bootstrap exchange: `joined` (our `MemberJoined`) to the inviter
    /// at `inviter_route` (its record `inviter_record`); a partial inviter
    /// hands it to the members our walk shows (S7c.8 (i),
    /// `rekindle_governance_runtime::bootstrap_peers`).
    pub(crate) async fn bootstrap_exchange(
        &self,
        community: &str,
        inviter_route: &[u8],
        inviter_record: &str,
        joined: &HeldOp,
    ) -> Exchange {
        use rekindle_governance_runtime::deps::GovernanceOpStore as _;
        if inviter_route.is_empty() {
            return Exchange::Unanswered("the inviter holds no route".into());
        }
        let joiner = BootstrapJoiner {
            pseudonym: hex::encode(joined.author.0),
            member_joined: OpRef {
                op_hash: joined.hash,
                device_key: joined.device_key,
                author: joined.author.clone(),
                author_record: joined.author_record.clone(),
                author_seq: joined.seq,
            },
            member_joined_op: joined.encoded.clone(),
            route: self.our_route_blob_impl(),
        };
        let walked = match rekindle_governance_runtime::request_bootstrap(
            self,
            inviter_route,
            inviter_record,
            community,
            &joiner,
        )
        .await
        {
            Ok(walked) => walked,
            Err(GovernanceRuntimeError::BootstrapRefused(reason)) => {
                tracing::debug!(
                    community,
                    source = "BootstrapRefused",
                    ?reason,
                    "join refused"
                );
                return Exchange::Refused(reason);
            }
            Err(e) => return Exchange::Unanswered(e.to_string()),
        };
        let Some((owner, db)) = self.owner_and_db() else {
            return Exchange::Unanswered("the identity is locked".into());
        };
        let id = community.to_owned();
        let record = joined.author_record.clone();
        if let Err(error) = db
            .call(move |conn| {
                rekindle_db::repo::communities::join::confirm(conn, &owner, &id, &record)
            })
            .await
        {
            return Exchange::Unanswered(format!("join confirmation not stored: {error}"));
        }
        for op in &walked {
            if let Err(e) = self.store_governance_op(community, op).await {
                tracing::warn!(community, error = %e, "bootstrap op not stored");
                return Exchange::Merged;
            }
        }
        rekindle_governance_runtime::rebuild_governance(self, community).await;
        Exchange::Merged
    }

    /// Our held `MemberJoined` of `community` whose hash is `hash`.
    pub(crate) async fn held_joined(&self, community: &str, hash: &[u8; 32]) -> Option<HeldOp> {
        use rekindle_governance_runtime::deps::GovernanceOpStore as _;
        let held = self.governance_ops(community).await.ok()?;
        held.into_iter().find(|op| op.hash.0 == *hash)
    }

    /// Queue the exchange of `joined` with the inviter at `inviter_record`
    /// as a `bootstrap` outbox row, tried until a member answers.
    pub(crate) async fn queue_bootstrap(
        &self,
        community: &str,
        inviter_record: &str,
        joined: &HeldOp,
    ) {
        let Some(bootstraps) = self.ctx.outbox.bootstraps() else {
            tracing::warn!(
                community,
                "no outbox: the bootstrap exchange is not retried"
            );
            return;
        };
        if let Err(error) = bootstraps
            .queue(community, inviter_record, &joined.hash.0)
            .await
        {
            tracing::warn!(community, %error, "bootstrap exchange not queued");
        }
    }
}
