use rekindle_db::repo;
use rekindle_outbox::StreamKind;
use rekindle_types::join_refusal::JoinRefusal;
use rekindle_types::subscription_events::{MembershipEvent, StreamFrame, SubscriptionEvent};

use super::HoldEnd;
use crate::host::test_fixtures::{create_ann, offline_host, seed_registry_community};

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
