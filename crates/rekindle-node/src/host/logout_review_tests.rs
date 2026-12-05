use rekindle_db::repo::outbox::{self, NewRow};
use rekindle_ipc::protocol::{IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_types::intent::{Escalation, IntentId, IntentProof, IntentReview};
use rekindle_types::message::SendState;

use super::tests::host_with_identity;
use crate::host::Host;

async fn unlocked_host(dir: &tempfile::TempDir) -> std::sync::Arc<Host> {
    let (host, identity) = host_with_identity(dir).await;
    let response = host
        .call(
            Caller::shell(),
            IpcRequest::Unlock {
                identity,
                passphrase: rekindle_test_fixtures::PASSPHRASE.into(),
            },
        )
        .await;
    assert!(matches!(response, IpcResponse::Ok { .. }));
    host
}

async fn queue(host: &Host, stream: &'static str, kind: &'static str, client_id: &'static str) {
    let owner_key = host.ctx.require_owner().unwrap();
    host.ctx
        .require_db()
        .unwrap()
        .call(move |conn| {
            outbox::enqueue_with_echo(
                conn,
                &NewRow {
                    owner_key: &owner_key,
                    stream,
                    client_id,
                    kind,
                    payload: &[],
                    // Move the outbox explicitly so the review/commit race is deterministic.
                    next_at: i64::MAX,
                    deadline: i64::MAX,
                    depends_on: None,
                },
                None,
            )
        })
        .await
        .unwrap();
}

async fn settle_first(host: &Host) -> i64 {
    let owner_key = host.ctx.require_owner().unwrap();
    host.ctx
        .require_db()
        .unwrap()
        .call(move |conn| {
            let settled = outbox::settle(conn, &owner_key, "first", SendState::Delivered)?;
            assert!(settled, "the test row was still queued");
            outbox::unsettled_count(conn, &owner_key)
        })
        .await
        .unwrap()
}

async fn logout_review(host: &Host, unsent: u32) -> IntentReview {
    let IpcResponse::IntentRequired(review) = host.call(Caller::shell(), IpcRequest::Logout).await
    else {
        panic!("logout must require a review");
    };
    assert_pending_work(&review, unsent);
    review
}

fn assert_pending_work(review: &IntentReview, unsent: u32) {
    assert_eq!(
        review.escalations,
        [Escalation::PendingWork {
            unsent,
            in_call: false,
            uploading: false,
        }]
    );
}

async fn commit_logout(host: &Host, intent_id: IntentId) -> IpcResponse {
    host.call(
        Caller::shell(),
        IpcRequest::IntentCommit {
            intent_id,
            proof: IntentProof::Commit,
        },
    )
    .await
}

#[tokio::test]
async fn logout_review_commits_after_a_partial_outbox_drain() {
    let dir = tempfile::tempdir().unwrap();
    let host = unlocked_host(&dir).await;
    queue(&host, "friend_handshake:test", "friend_handshake", "first").await;
    queue(&host, "dht_write:join-inbox/test", "dht_write", "second").await;
    let review = logout_review(&host, 2).await;

    assert_eq!(settle_first(&host).await, 1);

    let response = commit_logout(&host, review.intent_id).await;
    if let IpcResponse::IntentRequired(ref refreshed) = response {
        assert_pending_work(refreshed, 1);
        panic!("logout was re-reviewed after the unsent count fell from 2 to 1");
    }
    assert!(matches!(response, IpcResponse::Ok { .. }));
    assert!(host.ctx.require_owner().is_err(), "logout ends the session");
}

#[tokio::test]
async fn logout_review_refreshes_when_unsent_work_appears() {
    let dir = tempfile::tempdir().unwrap();
    let host = unlocked_host(&dir).await;
    queue(&host, "dht_write:join-inbox/test", "dht_write", "first").await;
    let review = logout_review(&host, 1).await;

    // With an empty outbox, a new logout runs immediately. To reach an
    // empty review through the public gate, let a held warning become stale.
    assert_eq!(settle_first(&host).await, 0);
    let IpcResponse::IntentRequired(empty) = commit_logout(&host, review.intent_id).await else {
        panic!("clearing the warning must refresh the held logout review");
    };
    assert_ne!(empty.intent_id, review.intent_id);
    assert!(empty.escalations.is_empty());
    assert!(host.ctx.require_owner().is_ok(), "session stays open");

    queue(&host, "dht_write:join-inbox/test", "dht_write", "second").await;

    let IpcResponse::IntentRequired(refreshed) = commit_logout(&host, empty.intent_id).await else {
        panic!("new unsent work must require a fresh logout review");
    };
    assert_ne!(refreshed.intent_id, empty.intent_id);
    assert_pending_work(&refreshed, 1);
    assert!(host.ctx.require_owner().is_ok(), "session stays open");
    assert!(matches!(
        commit_logout(&host, refreshed.intent_id).await,
        IpcResponse::Ok { .. }
    ));
    assert!(host.ctx.require_owner().is_err(), "logout ends the session");
}
