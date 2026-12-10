//! The inviter's key for a joiner admitted by any path (plan E3.2 D16,
//! RV2d). A joiner's `MemberJoined` reaches its inviter by the bootstrap
//! exchange, by the join inbox, or by gossip and the ring like any other
//! op. The first two queue the joiner's community key; a merge that
//! admits the join by the third queued nothing, so a joiner whose
//! bootstrap call was lost was a member with no key once its inbox
//! retired on the invite's last use. The merge is where every path meets,
//! so the inviter queues the key there for each member it newly holds
//! whose join cites an invite we created. `queue_key_for_joiner` is one
//! row per (member, generation) (the outbox client id), so the bootstrap
//! and inbox paths that also queue it add nothing.

use std::collections::HashSet;
use std::sync::Arc;

use rekindle_governance::diff::{GovernanceDiff, MemberChange};
use rekindle_governance::state::GovernanceState;
use rekindle_types::governance::GovernanceEntry;
use rekindle_types::id::PseudonymKey;

use super::HostGovernance;

/// Joins a merge admitted on our invites, to key (see the module doc).
pub(super) struct MergedJoins {
    /// Each joined member, with the hash of its `MemberJoined`.
    joined: Vec<(PseudonymKey, [u8; 32])>,
    /// The code hashes of the invites we created.
    codes: HashSet<String>,
}

/// The members `diff` joins, each with the hash of the `MemberJoined`
/// `next` holds for it, when `next` or `prev` holds an invite `me`
/// created (an invite used up may be revoked by the same merge), with
/// those invites' code hashes.
pub(super) fn joins_on_own_invites(
    prev: Option<&GovernanceState>,
    next: &GovernanceState,
    diff: Option<&GovernanceDiff>,
    me: &PseudonymKey,
) -> Option<MergedJoins> {
    let codes: HashSet<String> = prev
        .into_iter()
        .chain([next])
        .flat_map(|state| state.invites.values())
        .filter(|invite| invite.creator_pseudonym == *me)
        .map(|invite| invite.code_hash.clone())
        .collect();
    if codes.is_empty() {
        return None;
    }
    let joined: Vec<_> = diff?
        .membership
        .iter()
        .filter_map(|change| match change {
            MemberChange::Joined { member } if member != me => {
                (next.members.get(member)).map(|m| (member.clone(), m.joined.hash.0))
            }
            _ => None,
        })
        .collect();
    (!joined.is_empty()).then_some(MergedJoins { joined, codes })
}

impl HostGovernance {
    /// Queue the community key for each joined member of `joins` whose
    /// `MemberJoined` (by its hash) cites one of our invites (see the
    /// module doc). The row's route is left empty: its sender calls the member's
    /// published `M`/6 route, and the key drop is the durable copy for a
    /// joiner not yet reachable.
    pub(super) fn queue_keys_for_merged_joins(&self, community_id: &str, joins: MergedJoins) {
        let MergedJoins { joined, codes } = joins;
        let host = self.clone();
        let community = community_id.to_owned();
        self.ctx.community_scope(community_id).spawn_or_drop(
            "joiner key on merge",
            async move {
                let Ok(held) = host.governance_ops_impl(&community).await else {
                    return;
                };
                let set =
                    rekindle_governance_runtime::op_log::verify_held_with(&host, &community, &held);
                let deps =
                    crate::daemon::mek_rotation::DaemonMekAdapter::new(Arc::clone(&host.ctx));
                for (member, hash) in joined {
                    let cites_ours = set.ops.iter().any(|op| {
                        op.hash().0 == hash
                            && *op.author() == member
                            && matches!(
                                op.body(),
                                GovernanceEntry::MemberJoined { invite_proof: Some(proof), .. }
                                    if codes.contains(&proof.code_hash)
                            )
                    });
                    let pseudonym = hex::encode(member.0);
                    if !cites_ours || !host.member_reads_keys(&community, &pseudonym) {
                        continue;
                    }
                    if let Err(error) = host
                        .queue_key_for_joiner(&deps, &community, &pseudonym, &[])
                        .await
                    {
                        tracing::warn!(community = %community, %error, "merged joiner's key not queued");
                    }
                }
            },
        );
    }
}
