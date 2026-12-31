//! Plan FX3 follow-up KP (netsim d): a member locked through a rotation
//! unlocks a generation behind. The Host says so, `KeyStatus` Pending,
//! until a key holder answers its `RequestMEK`; then Current. The post
//! sealed under the key it missed is held while the key is owed, never
//! stored as damaged, so the member reads its text once the key lands.
//!
//! Five members, so the state is one ADR 0018 can produce: the creator
//! kicks one, one is locked (absent), and the three left are a strict
//! majority of the previous epoch's eligible rotators (ADR 0018 rule 3),
//! enough to confirm the rotation without the absent member.

use std::time::Duration;

use rekindle_ipc::protocol::{
    community::lifecycle, community::members, CommunityRequest, IpcRequest, LifecycleRequest,
    MemberRequest,
};
use rekindle_types::dto::community::KeyState;
use rekindle_types::subscription_events::{GovernanceEvent, SubscriptionEvent};

use crate::community::Community;
use crate::harness::{eventually, PASSPHRASE};

/// The community key generation node `i` holds, or 0 before it holds one.
async fn community_generation(community: &Community, i: usize) -> u64 {
    community
        .mek_list(i)
        .await
        .as_array()
        .into_iter()
        .flatten()
        .filter(|k| k["channel_id"].as_str().is_none_or(str::is_empty))
        .filter_map(|k| k["generation"].as_u64())
        .max()
        .unwrap_or(0)
}

/// Node `i`'s `CommunityView::key_status.state`, as its window reads it.
async fn shown_state(community: &Community, i: usize) -> String {
    let views = community.nodes[i]
        .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityViews(lifecycle::CommunityViews),
        )))
        .await;
    views
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|v| v["keyStatus"]["state"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn key_state(event: &SubscriptionEvent, want: KeyState) -> bool {
    matches!(
        event,
        SubscriptionEvent::Governance(GovernanceEvent::KeyStatus { status, .. })
            if status.state == want
    )
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_member_locked_through_a_rotation_waits_for_the_key_then_reads_the_gap() {
    let community = Community::of(5, 241).await;
    let bea = community.pseudonym(1).await;
    let before = community_generation(&community, 4).await;
    assert!(before > 0, "node 4 holds the community key");
    assert_eq!(shown_state(&community, 4).await, "current");
    let member = &community.nodes[4];
    let key = member.public_key.clone().expect("an identity");
    member
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    community.nodes[0]
        .ok(IpcRequest::Community(CommunityRequest::Members(
            MemberRequest::Kick(members::Kick {
                community: community.anchor.clone(),
                target_pseudonym: bea,
                reason: None,
            }),
        )))
        .await;
    for i in [0, 2, 3] {
        assert!(
            eventually(&community.sim, Duration::from_secs(180), || async {
                community_generation(&community, i).await > before
            })
            .await,
            "node {i} receives the rotated key"
        );
    }
    assert!(
        community.post(0, "sealed in the gap").await.is_ok(),
        "the creator posts under the new key"
    );
    assert!(
        community
            .reads(2, "sealed in the gap", Duration::from_secs(120))
            .await,
        "a key holder reads the gap post"
    );
    member
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
            identity: key,
            proof: rekindle_types::unlock::UnlockProof::Passphrase(PASSPHRASE.into()),
        }))
        .await;
    let events = member.events().await;
    let shown_pending = shown_state(&community, 4).await == "pending";
    assert!(
        eventually(&community.sim, Duration::from_secs(180), || async {
            community_generation(&community, 4).await > before
        })
        .await,
        "node 4 asks for and receives the key it missed: {}",
        community.mek_list(4).await
    );
    assert!(
        shown_pending || events.any(|e| key_state(e, KeyState::Pending)),
        "node 4 showed its key Pending after the unlock"
    );
    assert!(
        eventually(&community.sim, Duration::from_secs(60), || async {
            shown_state(&community, 4).await == "current"
        })
        .await,
        "node 4 shows its key Current once a holder answers"
    );
    assert!(
        events.any(|e| key_state(e, KeyState::Current)),
        "the Host published the Current status"
    );
    assert!(
        community
            .reads(4, "sealed in the gap", Duration::from_secs(120))
            .await,
        "node 4 reads the post sealed under the key it missed"
    );
}
