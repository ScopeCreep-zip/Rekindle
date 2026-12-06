use rekindle_db::repo;
use rekindle_ipc::protocol::{CommunityRequest, IpcRequest, IpcResponse, LifecycleRequest};
use rekindle_ipc::Caller;
use rekindle_ipc::HostApi;
use rekindle_outbox::StreamKind;
use rekindle_types::dto::community::CommunityView;
use rekindle_types::join_refusal::JoinRefusal;
use rekindle_types::subscription_events::{MembershipEvent, StreamFrame, SubscriptionEvent};

use super::HoldEnd;
use crate::host::test_fixtures::{create_ann, offline_host, seed_registry_community};

#[tokio::test]
async fn a_second_teardown_of_a_withdrawn_membership_is_a_no_op() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    let governance = host.governance();
    let membership = super::super::loader::membership(&host.ctx.communities.map().read()["c1"]);
    governance
        .forget_left_community(
            "c1",
            HoldEnd::JoinWithdrawn(JoinRefusal::NotAdmitted, [3; 32]),
        )
        .await
        .unwrap();
    let from = host.ctx.journal.head();

    governance
        .forget_left_community("c1", HoldEnd::Left)
        .await
        .unwrap();
    governance.leave(&membership).await.unwrap();
    governance
        .withdraw_locally("c1", HoldEnd::JoinRefusedAtOnce)
        .await
        .unwrap();
    let frames = host.ctx.journal.replay(from);
    assert!(
        !frames
            .iter()
            .any(|frame| matches!(frame, StreamFrame::Event(_))),
        "a second teardown publishes no events: {frames:?}"
    );
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn leaving_with_a_queued_bootstrap_cancels_it_and_ignores_a_late_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    host.ctx.outbox.senders.remove(StreamKind::Bootstrap);
    let bootstraps = host.ctx.outbox.bootstraps().unwrap();
    let hash = [3; 32];
    bootstraps.queue("c1", "inviter", &hash).await.unwrap();
    bootstraps.queue("c10", "inviter", &hash).await.unwrap();
    let from = host.ctx.journal.head();
    let governance = host.governance();

    // The local leave commits while MemberLeft is held. That still leaves
    // enough governance state for a refusal that was already in flight.
    governance.leave_locally("c1", HoldEnd::Left).await.unwrap();
    assert!(
        !governance.holds_community("c1"),
        "a departing community no longer accepts bootstrap"
    );
    governance
        .withdraw_refused_join("c1", &hash, &JoinRefusal::NotAdmitted)
        .await;

    let rows = host
        .ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| repo::outbox::prefix_rows(conn, &owner, "bootstrap:"))
        .await
        .unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| row.stream.as_str())
            .collect::<Vec<_>>(),
        ["bootstrap:c10"]
    );
    let notices: Vec<_> = host
        .ctx
        .journal
        .replay(from)
        .into_iter()
        .filter_map(|frame| {
            let StreamFrame::Event(event) = frame else {
                return None;
            };
            match event.event {
                SubscriptionEvent::Membership(event) => Some(event),
                _ => None,
            }
        })
        .collect();
    assert!(
        matches!(notices.as_slice(), [MembershipEvent::Forgotten { community, .. }] if community == "c1"),
        "only the leave is announced, so the buddy list has no JoinWithdrawn to toast: {notices:?}"
    );
    host.shutdown().await.unwrap();
}

/// Linux #84 `join-withdrawn` (2026-12-05): the withdrawal dropped the
/// community 2.3 s after unlock, before the community window had loaded,
/// so the window found neither the row nor the event (ADR 0013: nothing is
/// replayed). The Host lists a withdrawn join's last view, marked, for the
/// rest of the session; a plain leave lists nothing, and a re-join or the
/// session's end forgets it.
#[tokio::test]
async fn a_window_loading_after_a_withdrawal_still_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    let governance = host.governance();
    let membership = super::super::loader::membership(&host.ctx.communities.map().read()["c1"]);
    governance
        .forget_left_community(
            "c1",
            HoldEnd::JoinWithdrawn(JoinRefusal::InviteUsedUp, [3; 32]),
        )
        .await
        .unwrap();

    let views = read_community_views(&host, LifecycleRequest::CommunityWindowViews).await;
    let [view] = views.as_slice() else {
        panic!("the withdrawn join is listed once: {views:?}");
    };
    let withdrawn = view.withdrawn.as_ref().expect("marked withdrawn");
    assert!(
        read_community_views(&host, LifecycleRequest::CommunityViews)
            .await
            .is_empty()
    );
    assert_eq!(view.id, "c1");
    assert_eq!(
        withdrawn.reason_text,
        JoinRefusal::InviteUsedUp.withdrawn_text()
    );
    assert_eq!(withdrawn.op, hex::encode([3; 32]));
    assert_eq!(
        withdrawn.posting_disabled_reason,
        "Posting is disabled because the join was refused."
    );

    host.ctx.communities.install_membership(&membership, None);
    let views = read_community_views(&host, LifecycleRequest::CommunityWindowViews).await;
    assert!(
        matches!(views.as_slice(), [view] if view.id == "c1" && view.withdrawn.is_none()),
        "a re-join lists the live community only: {views:?}"
    );
    governance
        .forget_left_community("c1", HoldEnd::Left)
        .await
        .unwrap();
    assert!(
        read_community_views(&host, LifecycleRequest::CommunityWindowViews)
            .await
            .is_empty(),
        "a plain leave lists nothing"
    );
    host.shutdown().await.unwrap();
}

async fn read_community_views(
    host: &crate::host::Host,
    request: LifecycleRequest,
) -> Vec<CommunityView> {
    let response = host
        .call(
            Caller::shell(),
            IpcRequest::Community(CommunityRequest::Lifecycle(request)),
        )
        .await;
    let IpcResponse::Ok { data, .. } = response else {
        panic!("community views: {response:?}");
    };
    serde_json::from_value(data).unwrap()
}
