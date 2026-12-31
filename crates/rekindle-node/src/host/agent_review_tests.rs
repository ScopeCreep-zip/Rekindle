//! What an automation asks for and may not decide: its person does, on a
//! client of their own, and sees who asked.

use std::sync::Arc;

use rekindle_ipc::message::{AgentType, SecurityLevel};
use rekindle_ipc::protocol::{friend, identity, AgentCapability, IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, ConnId, HostApi};
use rekindle_types::intent::{
    Fact, IntentId, IntentOutcome, IntentProof, IntentReview, ProofRequired,
};
use rekindle_types::subscription_events::{Cursor, StreamFrame, SubscriptionEvent};

use super::tests::host_with_identity;
use crate::host::{held_reviews_of, Host};

const KEY: [u8; 32] = [0x42; 32];

fn caller(conn: u64, clearance: SecurityLevel, key: Option<[u8; 32]>) -> Caller {
    Caller {
        conn: ConnId::Bus(conn),
        clearance,
        verified_name: None,
        static_key: key,
    }
}

fn agent() -> Caller {
    caller(9, SecurityLevel::Agent, Some(KEY))
}

fn person() -> Caller {
    caller(1, SecurityLevel::Admin, None)
}

fn code(answer: &IpcResponse) -> Option<u32> {
    match answer {
        IpcResponse::Error { code, .. } => Some(*code),
        _ => None,
    }
}

fn commit(review: &IntentReview) -> IpcRequest {
    IpcRequest::IntentCommit {
        intent_id: review.intent_id,
        proof: match review.proof {
            ProofRequired::Acknowledge => IntentProof::Acknowledged,
            ProofRequired::TypeSubject => {
                IntentProof::Typed(review.subject.typed_name().to_owned())
            }
            _ => IntentProof::Commit,
        },
    }
}

fn cancel(intent_id: IntentId) -> IpcRequest {
    IpcRequest::IntentCancel { intent_id }
}

/// An unlocked host where the automation "reader", which may change
/// friends, asked to remove one; and the review of that.
async fn asked(dir: &tempfile::TempDir) -> (Arc<Host>, IntentReview) {
    let (host, ann) = host_with_identity(dir).await;
    let unlock = IpcRequest::from(identity::Unlock {
        identity: ann.clone(),
        proof: rekindle_types::unlock::UnlockProof::Passphrase(
            rekindle_test_fixtures::PASSPHRASE.into(),
        ),
    });
    let unlocked = host.call(Caller::shell(), unlock).await;
    assert_eq!(code(&unlocked), None, "{unlocked:?}");
    crate::daemon::clients::register_agent(
        &host.ctx,
        &hex::encode(KEY),
        "reader",
        AgentType::Bot,
        &[AgentCapability::FriendsWrite.as_str().to_owned()],
    )
    .await
    .expect("registered");
    let bob = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let peer = bob.clone();
    host.ctx
        .db
        .current()
        .expect("a database")
        .call(move |conn| rekindle_db::repo::friends::insert_accepted(conn, &ann, &peer, "Bob", 1))
        .await
        .expect("a friend");
    let remove = IpcRequest::from(friend::Remove { public_key: bob });
    match host.call(agent(), remove).await {
        IpcResponse::IntentRequired(review) => (host, review),
        other => panic!("expected a review, got {other:?}"),
    }
}

#[tokio::test]
async fn the_person_is_shown_what_an_automation_asked_for_and_who_asked() {
    let dir = tempfile::tempdir().expect("a folder");
    let (host, review) = asked(&dir).await;
    let who = Fact::AskedByAgent {
        name: "reader".into(),
    };
    assert!(review.facts.contains(&who), "{:?}", review.facts);
    let held = held_reviews_of(&host.ctx);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].review, review);
    // It waits for them also once the automation is gone.
    super::clear_connection(&host.ctx, 9);
    assert_eq!(held_reviews_of(&host.ctx).len(), 1);
}

#[tokio::test]
async fn an_automation_answers_no_review_on_any_connection() {
    let dir = tempfile::tempdir().expect("a folder");
    let (host, review) = asked(&dir).await;
    for request in [commit(&review), cancel(review.intent_id)] {
        let own = host.call(agent(), request.clone()).await;
        assert_eq!(code(&own), Some(403), "{own:?}");
        // The id is known to it, and so to a client it makes up.
        let stranger = caller(10, SecurityLevel::Open, Some([0x43; 32]));
        let other = host.call(stranger, request).await;
        assert_eq!(code(&other), Some(404), "{other:?}");
    }
    assert_eq!(held_reviews_of(&host.ctx).len(), 1, "it is still held");
}

#[tokio::test]
async fn the_person_decides_from_any_client_of_theirs() {
    let dir = tempfile::tempdir().expect("a folder");
    let (host, review) = asked(&dir).await;
    let answer = host.call(person(), commit(&review)).await;
    assert!(matches!(answer, IpcResponse::Ok { .. }), "{answer:?}");
    assert_eq!(held_reviews_of(&host.ctx).len(), 0);
}

/// Which holds were said to be answered since `from`, and how.
fn answered(host: &Host, from: Cursor) -> Vec<(IntentId, IntentOutcome)> {
    let frames = host.ctx.journal.replay(from);
    let settled = frames.into_iter().filter_map(|frame| match frame {
        StreamFrame::Event(event) => match event.event {
            SubscriptionEvent::IntentSettled { hold_id, outcome } => Some((hold_id, outcome)),
            _ => None,
        },
        _ => None,
    });
    settled.collect()
}

#[tokio::test]
async fn an_automation_is_told_how_its_person_answered() {
    for (allow, outcome) in [
        (true, IntentOutcome::Done),
        (false, IntentOutcome::Declined),
    ] {
        let dir = tempfile::tempdir().expect("a folder");
        let (host, review) = asked(&dir).await;
        let from = host.ctx.journal.head();
        // Not by its own try, which is refused.
        host.call(agent(), cancel(review.intent_id)).await;
        assert_eq!(answered(&host, from), []);
        let answer = if allow {
            commit(&review)
        } else {
            cancel(review.intent_id)
        };
        // A second click says nothing new.
        host.call(person(), answer.clone()).await;
        host.call(person(), answer).await;
        assert_eq!(answered(&host, from), [(review.intent_id, outcome)]);
    }
}

#[tokio::test]
async fn a_revoked_automation_leaves_nothing_to_answer() {
    let dir = tempfile::tempdir().expect("a folder");
    let (host, review) = asked(&dir).await;
    crate::daemon::clients::revoke(&host.ctx, "reader")
        .await
        .expect("revoked");
    assert_eq!(held_reviews_of(&host.ctx).len(), 0);
    let late = host.call(person(), commit(&review)).await;
    assert_eq!(code(&late), Some(404), "{late:?}");
}
