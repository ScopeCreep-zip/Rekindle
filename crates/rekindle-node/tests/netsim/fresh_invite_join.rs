//! A join through an invite minted right after the community was created
//! (live walk B60 → B61, finding IV1: on Linux 1 in 4 such joins was refused
//! 404 "This invite is not one the community knows"). The inviter hands the
//! link out only once its `InviteCreated` and its frontier are on `M`/2 and
//! `M`/3 (`apply::write_invite_created`, plan E3.2 S6 (4)), so a joiner that
//! walks from that frontier at once, with no settle wait, finds the invite
//! (`join_flow::check_invite`) on every seed.
//!
//! The seed set is `0..IV1_SEEDS` (default 8); a sweep sets it higher. Every
//! refused seed is collected with its trace hash into the assertion's message,
//! so one run names them all.

use std::num::NonZeroUsize;

use rekindle_governance_runtime::deps::GovernanceOpStore as _;
use rekindle_ipc::protocol::{
    community::lifecycle, CommunityRequest, IpcRequest, LifecycleRequest,
};
use rekindle_netsim::Fault;
use rekindle_records::chain::GAP_READS;
use rekindle_types::dht_layout::member_record::{FRONTIER, GOV_HEAD};
use rekindle_types::invite::InviteLink;
use rekindle_types::join_refusal::JoinRefusal;

use crate::community::Community;
use crate::invite_unpublished::creator_record;

fn seeds() -> u64 {
    std::env::var("IV1_SEEDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(8)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_fresh_invite_is_known_to_an_immediate_join() {
    let mut refused = Vec::new();
    for seed in 0..seeds() {
        let mut community = Community::create(2, 9_100 + seed).await;
        let link = community.invite().await;
        let joined = community.nodes[1]
            .call(IpcRequest::Community(CommunityRequest::Lifecycle(
                LifecycleRequest::CommunityJoin(lifecycle::CommunityJoin {
                    invite: link,
                    display_name: None,
                }),
            )))
            .await;
        if let Err(refusal) = joined {
            let hash = hex::encode(community.sim.trace().hash());
            refused.push((9_100 + seed, refusal.code, refusal.message, hash));
        }
    }
    assert_eq!(
        refused.len(),
        0,
        "joins refused through a fresh invite: {refused:?}"
    );
}

async fn mint_with_lagging_gov_head(community: &mut Community, count: NonZeroUsize) -> String {
    let creator = creator_record(community);
    let old_head = community.sim.network_get(&creator, GOV_HEAD).unwrap();
    let old_chain_seq = rekindle_codec::capnp_codec::chain::decode_chain_head(&old_head.data)
        .expect("the pre-invite log head decodes")
        .expect("the log holds genesis")
        .newest
        .last_seq;
    community.sim.fault(Fault::GetsFromLaggingReplica {
        node: 1,
        key: creator.clone(),
        subkey: GOV_HEAD,
        count,
    });
    let link = community.invite().await;
    let invite = InviteLink::parse(&link).expect("a minted invite link");
    assert!(old_chain_seq <= invite.invite_op_seq);
    assert!(community.sim.network_get(&creator, GOV_HEAD).unwrap().seq > old_head.seq);
    let frontier = community.sim.network_get(&creator, FRONTIER).unwrap();
    assert_eq!(frontier.seq, invite.frontier_seq);
    let frontier = rekindle_codec::governance_op::decode_frontier(&frontier.data)
        .expect("the published frontier");
    assert!(matches!(
        frontier.heads.as_slice(),
        [head] if head.op_hash == invite.invite_op
    ));
    link
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_fresh_invite_is_found_after_a_lagging_gov_head_read() {
    let mut community = Community::create(2, 9_501).await;
    let link = mint_with_lagging_gov_head(&mut community, NonZeroUsize::MIN).await;
    let invite = InviteLink::parse(&link).expect("a minted invite link");
    let joined = community.nodes[1]
        .call(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityJoin(lifecycle::CommunityJoin {
                invite: link,
                display_name: None,
            }),
        )))
        .await;
    if let Err(refusal) = joined {
        let unknown = JoinRefusal::InviteUnknown;
        assert!(
            refusal.code != unknown.code() || refusal.message != unknown.message(),
            "immediate join refused: {} {} {}",
            unknown.code(),
            unknown.name(),
            unknown.message()
        );
        panic!("immediate join failed with code {}", refusal.code);
    }
    let held = community.nodes[1]
        .host
        .governance()
        .governance_ops(&community.anchor)
        .await
        .expect("the joiner's op store");
    assert!(held.iter().any(|op| op.hash == invite.invite_op));
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_fresh_invite_reports_incomplete_history_when_gov_head_stays_behind() {
    let mut community = Community::create(2, 9_502).await;
    let count = NonZeroUsize::new(1 + GAP_READS).unwrap();
    let link = mint_with_lagging_gov_head(&mut community, count).await;
    let join = IpcRequest::Community(CommunityRequest::Lifecycle(
        LifecycleRequest::CommunityJoin(lifecycle::CommunityJoin {
            invite: link,
            display_name: None,
        }),
    ));
    let refusal = community.nodes[1]
        .call(join.clone())
        .await
        .expect_err("the walk cannot reach the frontier head");
    assert_eq!(refusal.code, 500);
    assert!(refusal
        .message
        .contains("This community's history is incomplete on the network"));
    assert!(refusal.message.ends_with("try again later."));
    // The ordinary get and every gap read consumed the fault. A fresh join
    // can now read the current log and use the very same invite.
    assert!(community.nodes[1].call(join).await.is_ok());
}

/// Decision (28)'s stale read (plan IV1b): the inviter and the joiner sit on
/// two sides of a placement split (`Fault::Partition`, node 2 reached by both),
/// so the inviter's `InviteCreated` and frontier land on the replicas beside
/// its side and node 2's, while the joiner's forced frontier read (0.5.8
/// `get_value.rs` `check_done`: done at `get_value_count` holders of the
/// newest value it saw) can settle on the pre-invite frontier its closest
/// replicas still agree on. The link names the op and the frontier seq it
/// was minted at, so the join reads past the stale frontier; no seed may be
/// refused `InviteUnknown`.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_stale_frontier_read_does_not_refuse_a_fresh_invite() {
    let mut refused = Vec::new();
    for seed in 0..seeds() {
        let seed = 9_300 + seed;
        let mut community = Community::create(5, seed).await;
        community.sim.fault(Fault::Partition {
            a: vec![0],
            b: vec![1, 3, 4],
        });
        let link = community.invite().await;
        let joined = community.nodes[1]
            .call(IpcRequest::Community(CommunityRequest::Lifecycle(
                LifecycleRequest::CommunityJoin(lifecycle::CommunityJoin {
                    invite: link,
                    display_name: None,
                }),
            )))
            .await;
        if let Err(refusal) = joined {
            let hash = hex::encode(community.sim.trace().hash());
            refused.push((seed, refusal.code, refusal.message, hash));
        }
    }
    assert_eq!(
        refused.len(),
        0,
        "joins refused across a placement split: {refused:?}"
    );
}
