//! Live A/B finding (2026-11-17): a member that left re-joins with a fresh
//! invite under the same community pseudonym (its `MemberJoined` is a later
//! op of its own chain, following its `MemberLeft`). The inviter merges the
//! re-join through the bootstrap exchange, every member lists it again, it
//! receives the community key (D16) and every member reads its next post,
//! a member joining later too.

use std::time::Duration;

use rekindle_governance_runtime::deps::GovernanceRuntimeDeps;
use rekindle_ipc::protocol::{community::lifecycle, LifecycleRequest};
use rekindle_ipc::protocol::{community::members, CommunityRequest, IpcRequest, MemberRequest};
use rekindle_netsim::{Fault, Records, Writes};
use rekindle_types::dht_layout::member_record;
use rekindle_types::id::PseudonymKey;

use crate::community::Community;
use crate::harness::eventually;

const LIMIT: Duration = Duration::from_secs(180);

/// The pseudonyms node `i` lists as the community's members.
async fn members(community: &Community, i: usize) -> Vec<String> {
    community.nodes[i]
        .call(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityMembers(lifecycle::CommunityMembers {
                anchor: community.anchor.clone(),
            }),
        )))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .map_or_default(|rows| {
            rows.iter()
                .filter_map(|r| r["pseudonymKey"].as_str().map(str::to_owned))
                .collect()
        })
}

async fn all_list(community: &Community, who: &str, listed: bool, nodes: &[usize]) -> bool {
    eventually(&community.sim, LIMIT, || async {
        let mut every = true;
        for &i in nodes {
            every &= members(community, i).await.iter().any(|p| p == who) == listed;
        }
        every
    })
    .await
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_member_that_left_rejoins_and_posts() {
    let mut community = Community::create(4, 317).await;
    community.join(1).await;
    community.join(2).await;
    let bea = community.pseudonym(1).await;
    assert!(
        all_list(&community, &bea, true, &[0, 2]).await,
        "every member lists bea"
    );
    community
        .post(1, "before leaving")
        .await
        .expect("bea posts");
    assert!(community.reads(2, "before leaving", LIMIT).await);

    leave(&community, 1, &bea).await;

    // A fresh invite; `join_with` asserts the re-joiner holds the key.
    community.join(1).await;
    assert_eq!(
        community.pseudonym(1).await,
        bea,
        "the same community pseudonym"
    );
    assert!(
        all_list(&community, &bea, true, &[0, 2]).await,
        "every member lists bea again"
    );
    community
        .post(1, "back again")
        .await
        .expect("the re-joiner posts");
    for i in [0, 2] {
        assert!(
            community.reads(i, "back again", LIMIT).await,
            "node {i} reads the re-joiner's post"
        );
    }
    // A member joining after the re-join walks the op DAG by `OpRef`
    // through the re-joiner's chain, whose `MemberJoined` lives on its
    // fresh member record.
    community.join(3).await;
    assert!(
        all_list(&community, &bea, true, &[3]).await,
        "a later joiner lists the re-joiner"
    );
    assert!(
        community.reads(3, "back again", LIMIT).await,
        "a later joiner reads the re-joiner's post"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn community_rejoin_recovers_from_first_mirror_write_offline() {
    let mut community = Community::of(3, 443).await;
    let bea = community.pseudonym(1).await;
    leave(&community, 1, &bea).await;
    let link = community.invite().await;
    community.sim.fault(Fault::WriteTryAgainOnce {
        node: 1,
        of: Writes::Subkey {
            subkey: 0,
            record: Some(Records::CreatedDflt(1)),
        },
    });
    community.join_with(1, link).await;
    assert_eq!(community.pseudonym(1).await, bea);
    assert!(all_list(&community, &bea, true, &[0, 2]).await);

    let state = community.nodes[0]
        .host
        .governance()
        .governance_state(&community.anchor)
        .expect("the inviter holds governance");
    let record = &state.members[&PseudonymKey::from_hex_lossy(&bea)].member_record;
    let head = community
        .sim
        .network_get(record, member_record::GOV_HEAD)
        .expect("the fresh member record holds a governance head");
    let head = rekindle_codec::capnp_codec::chain::decode_chain_head(&head.data)
        .expect("decode the governance head")
        .expect("a page pointer");
    let mut page = head.newest;
    loop {
        let value = community
            .sim
            .network_get(&page.page_key, 0)
            .expect("the governance page landed");
        let decoded = rekindle_codec::capnp_codec::chain::decode_chain_page(&value.data)
            .expect("decode the governance page");
        match decoded.prev {
            Some(prev) => page = prev,
            None => break,
        }
    }
    assert_eq!(page.first_seq, 1);
    assert_eq!(community.sim.app_sets_at(1, &page.page_key, 0), 2);

    community
        .post(0, "welcome back")
        .await
        .expect("owner posts");
    assert!(community.reads(1, "welcome back", LIMIT).await);
    community
        .post(1, "back again")
        .await
        .expect("rejoiner posts");
    assert!(community.reads(0, "back again", LIMIT).await);
}

/// Node `i` leaves; every other member of nodes 0 and 2 stops listing it.
async fn leave(community: &Community, i: usize, who: &str) {
    community.nodes[i]
        .call_held(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityLeave(lifecycle::CommunityLeave {
                anchor: community.anchor.clone(),
            }),
        )))
        .await
        .expect("the leave commits");
    assert!(
        all_list(community, who, false, &[0, 2]).await,
        "the leaver is gone from every list"
    );
}

/// Node `reader`'s merged departure heads of `departed`'s channel outboxes
/// (plan E3.3: posts are entries of the author's own outbox, `M`/4), as
/// (member record, chain seq) pairs.
fn outbox_heads(community: &Community, reader: usize, departed: &str) -> Vec<(String, u32)> {
    let governance = community.nodes[reader].host.governance();
    (governance.governance_state(&community.anchor))
        .and_then(|state| {
            (state.departed_heads)
                .get(&PseudonymKey::from_hex_lossy(departed))
                .cloned()
        })
        .map_or_default(|heads| {
            (heads.into_iter())
                .flat_map(|(record, held)| {
                    held.into_iter().map(move |(seq, _)| (record.clone(), seq))
                })
                .collect()
        })
}

/// A/B finding F8-1 (2026-11-17): the owner kicks a member right after it
/// left, re-joined and posted, before the registry poll puts it on the
/// roster. Since plan E3.3 the member posts to its own channel outbox, and
/// its re-join writes a fresh member record: the removal heads the outbox
/// of the current record and keeps the leave's head of the old record
/// beside it, so every member records both heads and a member joining after
/// the kick keeps the member's post from the current record.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_kick_right_after_a_rejoin_heads_the_current_slot_and_keeps_the_old() {
    let mut community = Community::create(4, 331).await;
    community.join(1).await;
    community.join(2).await;
    let bea = community.pseudonym(1).await;
    assert!(
        all_list(&community, &bea, true, &[0, 2]).await,
        "every member lists bea"
    );
    community
        .post(1, "before leaving")
        .await
        .expect("bea posts");
    assert!(community.reads(0, "before leaving", LIMIT).await);
    leave(&community, 1, &bea).await;
    community.join(1).await;
    community
        .post(1, "back again")
        .await
        .expect("the re-joiner posts");
    assert!(
        community.reads(0, "back again", LIMIT).await,
        "the owner reads the re-joiner's post"
    );
    community.nodes[0]
        .ok(IpcRequest::Community(CommunityRequest::Members(
            MemberRequest::Kick(members::Kick {
                community: community.anchor.clone(),
                target_pseudonym: bea.clone(),
                reason: None,
            }),
        )))
        .await;
    for reader in [0, 2] {
        assert!(
            eventually(&community.sim, LIMIT, || async {
                let heads = outbox_heads(&community, reader, &bea);
                let records: std::collections::BTreeSet<_> = heads.iter().map(|(r, _)| r).collect();
                heads.len() == 2 && records.len() == 2
            })
            .await,
            "node {reader} holds the leave's head of the old record and the kick's head of \
             the current one (holds {:?})",
            outbox_heads(&community, reader, &bea)
        );
    }
    // Plan E3.3: a member joining after the kick holds no key of the
    // pre-kick generation (plan S9 item (iii)), so it cannot link the
    // member's outbox entries to a channel (the tag is derived from that
    // key), as the slot record's position once did. The kick's head of the
    // current record is checked where the key is held: node 2 keeps the
    // re-joiner's post through it.
    assert!(
        community.reads(2, "back again", LIMIT).await,
        "a member holding the key keeps the current record's entry after the kick"
    );
}
