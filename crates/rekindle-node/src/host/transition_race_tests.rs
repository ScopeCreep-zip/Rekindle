//! #113 invariants I1-I2 under the database as the Host runs it: one
//! thread, its calls run in the order queued, every call a yield. A peer's
//! message is replayed through its real handler (`replay_unprocessed`)
//! while a user action runs, joined in both orders, so each handler's
//! read and write fall on either side of the action's commit every time.
//! Whichever order, the friendship ends where the later commit puts it.

use rekindle_codec::capnp_codec::direct::{DirectBody, FriendRequest, RequestAuth};
use rekindle_ipc::protocol::{IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_transport::operations::direct::replay_unprocessed;
use rekindle_types::friend_store::FriendshipState;
use rekindle_types::intent::{IntentProof, ProofRequired};

use super::adapters::friends::HostFriends;
use super::direct_tests::{ann, pending};
use super::game_totals_tests::{accept, open_session};
use super::Host;

/// `request`'s commit, proven as the CLI proves it (`--yes`, the typed
/// subject, the passphrase): the review taken now, the action left to run
/// when the commit is sent.
pub(super) async fn reviewed(host: &Host, request: IpcRequest) -> IpcRequest {
    let IpcResponse::IntentRequired(review) = host.call(Caller::shell(), request).await else {
        panic!("the action was not held for review");
    };
    let proof = match review.proof {
        ProofRequired::None | ProofRequired::Commit => IntentProof::Commit,
        ProofRequired::Acknowledge => IntentProof::Acknowledged,
        ProofRequired::TypeSubject => IntentProof::Typed(review.subject.typed_name().to_owned()),
        ProofRequired::Passphrase => {
            IntentProof::Passphrase(rekindle_test_fixtures::PASSPHRASE.to_string().into())
        }
    };
    IpcRequest::IntentCommit {
        intent_id: review.intent_id,
        proof,
    }
}

/// Our stored friendship with `peer`.
pub(super) async fn stored(host: &Host, owner: [u8; 32], peer: [u8; 32]) -> Option<FriendshipState> {
    let (o, p) = (hex::encode(owner), hex::encode(peer));
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            Ok(rekindle_db::repo::friends::load_all(conn, &o)?
                .into_iter()
                .find(|f| f.public_key == p)
                .map(|f| f.friendship_state))
        })
        .await
        .unwrap()
}

/// Ann, holding a session with Bob (a friendship that ended and that she
/// asked to start again, E2.5h keeps its sessions), whose request she
/// sent: Bob `pending_out` on her side, stored and projected.
async fn asked_again(
    dir: &tempfile::TempDir,
    theirs: &tempfile::TempDir,
) -> (std::sync::Arc<Host>, [u8; 32], [u8; 32]) {
    let (host, owner) = ann(dir).await;
    let (other, bob) = ann(theirs).await;
    open_session(&host, owner, &other, bob).await;
    let (o, b) = (hex::encode(owner), hex::encode(bob));
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            conn.execute(
                "UPDATE friends SET friendship_state = 'pending_out' \
                 WHERE owner_key = ?1 AND public_key = ?2",
                (&o, &b),
            )
            .map(drop)
        })
        .await
        .unwrap();
    if let Some(f) = host
        .ctx
        .session
        .write()
        .as_mut()
        .and_then(|s| s.friends.get_mut(&hex::encode(bob)))
    {
        f.friendship_state = FriendshipState::PendingOut;
    }
    (host, owner, bob)
}

/// Run `message` from `bob` through its handler while Ann removes him,
/// the removal's commit queued `first` or second; Bob's state after.
async fn across_a_removal(message: &DirectBody, removal_first: bool) -> Option<FriendshipState> {
    let (dir, theirs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (host, owner, bob) = asked_again(&dir, &theirs).await;
    pending(&host, owner, bob, 1, message).await;
    let remove = reviewed(
        &host,
        IpcRequest::FriendRemove {
            public_key: hex::encode(bob),
        },
    )
    .await;
    let friends = HostFriends::of(&host.ctx);
    let removal = host.call(Caller::shell(), remove);
    let replay = replay_unprocessed(&friends);
    let removed = if removal_first {
        tokio::join!(removal, replay).0
    } else {
        tokio::join!(replay, removal).1
    };
    assert!(
        matches!(removed, IpcResponse::Ok { .. }),
        "the removal applied (removal first: {removal_first}): {removed:?}"
    );
    stored(&host, owner, bob).await
}

/// Late accept across a removal (finding 2 of the third #113 review): Bob's
/// accept of Ann's request is handled while she removes him. Once her
/// removal commits, his accept finds no request of hers waiting and
/// leaves him removed: never an accepted friend she just removed.
#[tokio::test]
async fn a_late_accept_across_a_removal_leaves_it_removed() {
    for removal_first in [true, false] {
        let state = across_a_removal(&accept(), removal_first).await;
        assert_eq!(
            state,
            Some(FriendshipState::Removing),
            "removed, not accepted again (removal first: {removal_first})"
        );
    }
}

/// Crossing requests across a removal: Ann's request to Bob and his to her
/// crossed, and his is handled while she removes him. The crossing accept
/// applies only to her request still waiting: after her removal commits,
/// he stays removed.
#[tokio::test]
async fn a_crossing_request_across_a_removal_leaves_it_removed() {
    let request = DirectBody::FriendRequest(FriendRequest {
        display_name: "Bob".to_string(),
        message: "hi".to_string(),
        profile_dht_key: String::new(),
        route_blob: Vec::new(),
        mailbox_dht_key: String::new(),
        auth: RequestAuth::Token("t".to_string()),
        reply: rekindle_codec::message::envelope::InboxCapability {
            record_key: format!("VLD0:{}", "B".repeat(43)),
            writer: "w".to_string(),
        },
        chain_record_key: format!("VLD0:{}", "C".repeat(43)),
    });
    for removal_first in [true, false] {
        let state = across_a_removal(&request, removal_first).await;
        assert_eq!(
            state,
            Some(FriendshipState::Removing),
            "removed, not accepted by the crossing (removal first: {removal_first})"
        );
    }
}
