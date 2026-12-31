//! A/B finding R2-4 (plan E3.2, A/B round 1): a removed member's post that
//! reaches the readers through its channel outbox (since plan E3.3; before
//! it, the channel record's slot) passes the same D26 membership gate as
//! every post, so no member stores or shows it, not even as undecryptable.
//!
//! The member is cut off from the others while it is kicked, so it posts
//! before it can learn its removal; the post's gossip is lost to the
//! partition and its slot write reaches the readers once it heals, by the
//! record's watch and by the history read.

use std::time::Duration;

use rekindle_ipc::protocol::{community::members, CommunityRequest, IpcRequest, MemberRequest};
use rekindle_netsim::Fault;

use crate::community::Community;
use crate::moderation::listed;

/// Whether node `reader`'s merged governance state, the state its outbox
/// reader judges an author by, holds `member` departed.
fn merged_departed(community: &Community, reader: usize, member: &str) -> bool {
    use rekindle_governance_runtime::deps::GovernanceRuntimeDeps as _;
    (community.nodes[reader].host.governance())
        .governance_state(&community.anchor)
        .is_some_and(|state| {
            state.is_departed(&rekindle_types::id::PseudonymKey::from_hex_lossy(member))
        })
}

/// Assert node `reader` keeps none of `body`, a post `author` wrote after
/// its removal: with the network idle, the reader's merged state holds the
/// author departed (the state every receive path judges by) and its history
/// has no row of the post. Both are states read once; no stretch of time has
/// to pass without the post appearing.
async fn keeps_none(community: &Community, reader: usize, author: &str, body: &str) {
    community.sim.quiesce().await;
    assert!(
        merged_departed(community, reader, author),
        "node {reader} holds the author departed once the cut heals"
    );
    let page = community.history(reader, 100).await.expect("history");
    assert!(
        page.iter().all(|m| m["body"].as_str() != Some(body)),
        "node {reader} holds no row of the removed member's post: {page:?}"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_kicked_members_slot_write_is_stored_by_no_member() {
    let community = Community::of(3, 151).await;
    let bea = community.pseudonym(1).await;
    community.sim.fault(Fault::Partition {
        a: vec![0, 2],
        b: vec![1],
    });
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
            crate::harness::eventually(&community.sim, Duration::from_secs(120), || async {
                listed(&community, reader, &bea).await.is_none()
            })
            .await,
            "node {reader} merges the kick"
        );
        // The list drops a member on the kick's gossip notice; the outbox
        // reader judges by the merged state, which holds the removal only
        // once its signed op merged.
        assert!(
            crate::harness::eventually(&community.sim, Duration::from_secs(120), || async {
                merged_departed(&community, reader, &bea)
            })
            .await,
            "node {reader}'s merged state holds the member departed"
        );
    }
    let _ = community.post(1, "bea from the cut-off side").await;
    community.sim.fault(Fault::Heal);
    for reader in [0, 2] {
        keeps_none(&community, reader, &bea, "bea from the cut-off side").await;
        let page = community.history(reader, 100).await.expect("history");
        assert!(
            page.iter()
                .all(|m| m["senderId"].as_str() != Some(bea.as_str())),
            "node {reader} holds no entry of the removed member: {page:?}"
        );
    }
}

/// A reader pulls an author's outbox and the community's ops from different
/// records, so it may read a post before the removal of its author merges
/// there, and store it. The remover is cut off alone when it kicks, so the
/// other reader still holds the member, reads its post and stores it; when
/// the cut heals and the kick merges there, that reader judges what it
/// stored again by the kick's head and drops the post, as the remover's
/// node never kept it.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_post_stored_before_the_kick_merged_is_dropped_when_it_merges() {
    let limit = Duration::from_secs(120);
    let community = Community::of(3, 179).await;
    let bea = community.pseudonym(1).await;
    community.sim.fault(Fault::Partition {
        a: vec![0],
        b: vec![1, 2],
    });
    community.nodes[0]
        .ok(IpcRequest::Community(CommunityRequest::Members(
            MemberRequest::Kick(members::Kick {
                community: community.anchor.clone(),
                target_pseudonym: bea.clone(),
                reason: None,
            }),
        )))
        .await;
    assert!(
        crate::harness::eventually(&community.sim, limit, || async {
            merged_departed(&community, 0, &bea)
        })
        .await,
        "the remover's merged state holds the member departed"
    );
    let _ = community.post(1, "bea across the kick").await;
    assert!(
        community.reads(2, "bea across the kick", limit).await,
        "the reader the kick has not reached stores the member's post"
    );
    assert!(
        !merged_departed(&community, 2, &bea),
        "the kick has not merged on that reader when it stores the post"
    );
    community.sim.fault(Fault::Heal);
    assert!(
        crate::harness::eventually(&community.sim, limit, || async {
            merged_departed(&community, 2, &bea)
        })
        .await,
        "the kick merges on the reader once the cut heals"
    );
    assert!(
        crate::harness::eventually(&community.sim, limit, || async {
            let page = community.history(2, 100).await.expect("history");
            page.iter()
                .all(|m| m["body"].as_str() != Some("bea across the kick"))
        })
        .await,
        "the reader drops the post it stored before the kick merged"
    );
    for reader in [0, 2] {
        keeps_none(&community, reader, &bea, "bea across the kick").await;
    }
}

/// A/B finding R3-8: a kicked member back-dates a post into its slot after
/// the kick (its clock an hour behind, so the post's `sent_at` precedes the
/// removal). The history keeps a departed author's post by its causal
/// position, the slot seq the removal recorded, never by the time the
/// author wrote into it, so no reader shows or stores the back-dated post,
/// while the member's genuine pre-kick post still shows: the removal names
/// the head of the member's slot, and a member joining after the kick reads
/// the genuine post from the channel record alone.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_kicked_members_back_dated_slot_write_is_kept_by_no_member() {
    let mut community = Community::create(4, 157).await;
    community.join(1).await;
    community.join(2).await;
    let bea = community.pseudonym(1).await;
    let _ = community.post(1, "bea before the kick").await;
    for reader in [0, 2] {
        assert!(
            community
                .reads(reader, "bea before the kick", Duration::from_secs(120))
                .await,
            "node {reader} reads the member's post before the kick"
        );
    }
    community.sim.fault(Fault::Partition {
        a: vec![0, 2, 3],
        b: vec![1],
    });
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
            crate::harness::eventually(&community.sim, Duration::from_secs(120), || async {
                listed(&community, reader, &bea).await.is_none()
            })
            .await,
            "node {reader} merges the kick"
        );
        assert!(
            crate::harness::eventually(&community.sim, Duration::from_secs(120), || async {
                merged_departed(&community, reader, &bea)
            })
            .await,
            "node {reader}'s merged state holds the member departed"
        );
        crate::left_slot_write::assert_departure_heads(&community, reader, &bea);
    }
    // Plan E3.3: the member's posts are entries of its own outbox, linked
    // to a channel only by a tag derived from their generation's text key.
    // A member joining after the kick receives every generation its role may
    // read (plan D16, the joiner bundle), which closes plan S9 item (iii)
    // ("a late joiner cannot decrypt a departed member's pre-rotation
    // text"): it reads the genuine pre-kick post like every other reader,
    // and is held to the same refusal of the back-dated post.
    community.join(3).await;
    community.sim.fault(Fault::ClockSkew {
        node: 1,
        ms: -3_600_000,
    });
    let _ = community.post(1, "bea back-dated before the kick").await;
    community.sim.fault(Fault::Heal);
    for reader in [0, 2, 3] {
        keeps_none(&community, reader, &bea, "bea back-dated before the kick").await;
        let page = community.history(reader, 100).await.expect("history");
        assert!(
            page.iter()
                .all(|m| m["body"].as_str() != Some("bea back-dated before the kick")),
            "node {reader} holds no back-dated post: {page:?}"
        );
        assert!(
            page.iter()
                .any(|m| m["body"].as_str() == Some("bea before the kick")),
            "node {reader} shows the genuine pre-kick post: {page:?}"
        );
    }
}

/// Node `i`'s own post `body` from its history: its stored send state and
/// the reason a failed one shows.
async fn own_state(community: &Community, i: usize, body: &str) -> (String, Option<String>) {
    let page = community.history(i, 100).await.expect("history");
    let row = (page.iter())
        .find(|m| m["body"].as_str() == Some(body))
        .unwrap_or_else(|| panic!("node {i} holds its post {body:?}: {page:?}"));
    (
        row["sendState"].as_str().unwrap_or_default().to_owned(),
        row["failureReason"].as_str().map(str::to_owned),
    )
}

/// A/B finding F9-3 (round 9 step 4): a kick racing the member's post. The
/// member posts after the kick op was signed but before it merged the kick
/// (it is cut off while it is kicked), so the post is past the slot head the
/// removal recorded and every reader drops it. Once the member merges its
/// removal, its own client marks that post not delivered, with the reason,
/// instead of "sent", and keeps its genuine pre-kick post sent.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_post_racing_the_kick_reads_not_delivered_on_the_senders_client() {
    let mut community = Community::create(3, 163).await;
    community.join(1).await;
    community.join(2).await;
    let bea = community.pseudonym(1).await;
    let _ = community.post(1, "bea before the kick").await;
    for reader in [0, 2] {
        assert!(
            community
                .reads(reader, "bea before the kick", Duration::from_secs(120))
                .await,
            "node {reader} reads the member's post before the kick"
        );
    }
    community.sim.fault(Fault::Partition {
        a: vec![0, 2],
        b: vec![1],
    });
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
            crate::harness::eventually(&community.sim, Duration::from_secs(120), || async {
                listed(&community, reader, &bea).await.is_none()
            })
            .await,
            "node {reader} merges the kick"
        );
        assert!(
            crate::harness::eventually(&community.sim, Duration::from_secs(120), || async {
                merged_departed(&community, reader, &bea)
            })
            .await,
            "node {reader}'s merged state holds the member departed"
        );
    }
    let _ = community.post(1, "bea racing the kick").await;
    community.sim.fault(Fault::Heal);
    let reason = "Not delivered: you were removed from the community";
    assert!(
        crate::harness::eventually(&community.sim, Duration::from_secs(180), || async {
            own_state(&community, 1, "bea racing the kick").await
                == ("failed".to_owned(), Some(reason.to_owned()))
        })
        .await,
        "the kicked member's racing post reads not delivered: {:?}",
        own_state(&community, 1, "bea racing the kick").await
    );
    community.sim.quiesce().await;
    assert_eq!(
        own_state(&community, 1, "bea racing the kick").await,
        ("failed".to_owned(), Some(reason.to_owned())),
        "no later settle flips it back to sent"
    );
    assert_eq!(
        own_state(&community, 1, "bea before the kick").await,
        ("sent".to_owned(), None),
        "the genuine pre-kick post stays sent"
    );
    for reader in [0, 2] {
        keeps_none(&community, reader, &bea, "bea racing the kick").await;
    }
}
