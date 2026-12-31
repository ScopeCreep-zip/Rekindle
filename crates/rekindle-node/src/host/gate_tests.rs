//! The one intent gate, through `HostApi::call` on an offline host
//! (plan D3.3).

use rekindle_ipc::message::SecurityLevel;
use rekindle_ipc::protocol::{dm, friend, outbox, read, FriendRequest, IpcRequest, IpcResponse};
use rekindle_types::intent::{IntentClass, IntentProof, IntentReview, ProofRequired};

use crate::host::test_fixtures::{messages_of, offline_host};
use crate::host::{identity, Host};
use rekindle_ipc::{Caller, ConnId, HostApi};

fn bus(conn: u64) -> Caller {
    Caller {
        conn: ConnId::Bus(conn),
        clearance: SecurityLevel::Admin,
        verified_name: None,
        static_key: None,
    }
}

/// A host with one identity, created and locked again.
pub(crate) async fn host_with_identity(dir: &tempfile::TempDir) -> (std::sync::Arc<Host>, String) {
    let host = offline_host(dir).await;
    let created = identity::create(
        host.root(),
        &host.identity_stores(),
        Some("Ann"),
        rekindle_test_fixtures::PASSPHRASE,
        1,
        &rekindle_utils::random::OsRandom,
    )
    .await
    .unwrap();
    let public_key = created.public_key.clone();
    drop(created);
    identity::lock(&host.identity_stores()).await;
    (host, public_key)
}

fn review(answer: IpcResponse) -> IntentReview {
    match answer {
        IpcResponse::IntentRequired(review) => review,
        other => panic!("expected a review, got {other:?}"),
    }
}

fn code(answer: &IpcResponse) -> Option<u32> {
    match answer {
        IpcResponse::Error { code, .. } => Some(*code),
        _ => None,
    }
}

/// Deleting an identity is Protected: held for its passphrase, refused on
/// a wrong one (still held), run once on the right one, its answer
/// repeated for the same id, and unknown to another connection.
#[tokio::test]
async fn a_protected_delete_runs_once_on_its_passphrase() {
    let dir = tempfile::tempdir().unwrap();
    let (host, public_key) = host_with_identity(&dir).await;
    let delete = IpcRequest::from(rekindle_ipc::protocol::identity::Delete {
        identity: public_key.clone(),
    });
    let held = review(host.call(bus(1), delete).await);
    assert_eq!(held.class, IntentClass::Protected);
    assert_eq!(held.proof, ProofRequired::Passphrase);

    let commit = |passphrase: &str| IpcRequest::IntentCommit {
        intent_id: held.intent_id,
        proof: IntentProof::Passphrase(passphrase.to_string().into()),
    };
    assert_eq!(code(&host.call(bus(1), commit("wrong")).await), Some(401));
    assert_eq!(
        code(
            &host
                .call(bus(2), commit(rekindle_test_fixtures::PASSPHRASE))
                .await
        ),
        Some(404)
    );
    let ran = host
        .call(bus(1), commit(rekindle_test_fixtures::PASSPHRASE))
        .await;
    assert!(
        matches!(
            ran,
            IpcResponse::Ok {
                reversibility: Some(_),
                ..
            }
        ),
        "{ran:?}"
    );
    assert_eq!(identity::list(host.root()).unwrap().len(), 0);
    let again = host
        .call(bus(1), commit(rekindle_test_fixtures::PASSPHRASE))
        .await;
    assert!(matches!(again, IpcResponse::Ok { .. }), "{again:?}");
}

/// A cancelled action cannot be committed; a closed connection's actions
/// are dropped.
#[tokio::test]
async fn cancelled_and_disconnected_actions_are_gone() {
    let dir = tempfile::tempdir().unwrap();
    let (host, public_key) = host_with_identity(&dir).await;
    let delete = || {
        IpcRequest::from(rekindle_ipc::protocol::identity::Delete {
            identity: public_key.clone(),
        })
    };
    let first = review(host.call(bus(1), delete()).await);
    let cancelled = host
        .call(
            bus(1),
            IpcRequest::IntentCancel {
                intent_id: first.intent_id,
            },
        )
        .await;
    assert!(matches!(cancelled, IpcResponse::Ok { .. }));
    let commit = |id| IpcRequest::IntentCommit {
        intent_id: id,
        proof: IntentProof::Passphrase(rekindle_test_fixtures::PASSPHRASE.to_string().into()),
    };
    assert_eq!(
        code(&host.call(bus(1), commit(first.intent_id)).await),
        Some(404)
    );

    let second = review(host.call(bus(3), delete()).await);
    crate::host::gate::clear_connection(&host.ctx, 3);
    assert_eq!(
        code(&host.call(bus(3), commit(second.intent_id)).await),
        Some(404)
    );
    assert_eq!(identity::list(host.root()).unwrap().len(), 1);
}

/// Ann, unlocked from the window, and a friend who rotated from a key she verified to
/// `rotated` (their `signal_identities` row, as `IdentityRotated` leaves it).
async fn ann_with_rotated_verified_friend(
    dir: &tempfile::TempDir,
) -> (std::sync::Arc<Host>, String) {
    let (host, ann) = host_with_identity(dir).await;
    let unlocked = host
        .call(
            Caller::shell(),
            IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
                identity: ann.clone(),
                proof: rekindle_types::unlock::UnlockProof::Passphrase(
                    rekindle_test_fixtures::PASSPHRASE.into(),
                ),
            }),
        )
        .await;
    assert!(code(&unlocked).is_none(), "{unlocked:?}");
    let owner: [u8; 32] = hex::decode(&ann).unwrap().try_into().unwrap();
    let (first, rotated) = (
        rekindle_crypto::Identity::generate().public_key_bytes(),
        rekindle_crypto::Identity::generate().public_key_bytes(),
    );
    let earlier = rekindle_crypto::Identity::generate().public_key_bytes();
    crate::host::test_fixtures::befriend(&host, &ann, &hex::encode(rotated)).await;
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            use rekindle_db::repo::signal_identities as ids;
            ids::rotate(conn, &owner, &earlier, &first, 1)?;
            ids::mark_verified(conn, &owner, &first, 2)?;
            ids::rotate(conn, &owner, &first, &rotated, 3)
        })
        .await
        .unwrap();
    (host, hex::encode(rotated))
}

async fn safety_number(host: &Host, peer: &str) -> rekindle_types::dto::friends::SafetyNumberView {
    let answer = host
        .call(
            bus(1),
            IpcRequest::from(friend::SafetyNumber { peer: peer.into() }),
        )
        .await;
    read::<friend::SafetyNumber>(answer).expect("the safety number")
}

/// A send to a friend whose verified key changed is held on
/// `VerifiedKeyChanged` (TrustChanging, plan E2.3); committing it is the
/// acknowledgement, which the send's own row carries; `verified` stays
/// cleared, and marking the new key verified is its own reviewed action.
#[tokio::test]
async fn a_verified_key_change_holds_the_send_until_it_is_acknowledged() {
    use rekindle_types::intent::{Escalation, Fact, IntentKind, Reversibility};
    let dir = tempfile::tempdir().unwrap();
    let (host, peer) = ann_with_rotated_verified_friend(&dir).await;
    let before = safety_number(&host, &peer).await;
    assert!(before.changed && !before.verified);
    assert_eq!(before.digits.len(), 60);
    assert!(before.qr_rows.len() >= 21);

    let send = IpcRequest::from(dm::Send {
        peer_key: peer.clone(),
        body: "still you?".into(),
        reply_to: None,
        draft: None,
    });
    let held = review(host.call(bus(1), send).await);
    assert_eq!(held.class, IntentClass::TrustChanging);
    assert!(matches!(
        held.escalations.as_slice(),
        [Escalation::VerifiedKeyChanged { new_safety_number, .. }] if *new_safety_number == before.digits
    ));
    // No session exists offline, so the send itself fails; its row, and
    // the acknowledgement with it, are kept.
    host.call(
        bus(1),
        IpcRequest::IntentCommit {
            intent_id: held.intent_id,
            proof: IntentProof::Acknowledged,
        },
    )
    .await;
    let after = safety_number(&host, &peer).await;
    assert!(!after.changed && !after.verified);

    let mark = review(
        host.call(
            bus(1),
            IpcRequest::from(friend::MarkVerified { peer: peer.clone() }),
        )
        .await,
    );
    assert_eq!(
        (mark.kind, mark.class),
        (IntentKind::MarkVerified, IntentClass::TrustChanging)
    );
    assert_eq!(mark.proof, ProofRequired::Acknowledge);
    assert_eq!(
        mark.facts,
        [Fact::SafetyNumber {
            safety_number: before.digits.clone()
        }]
    );
    assert_eq!(
        mark.reversibility,
        Reversibility::ReversibleByInverse(IntentKind::ClearVerification)
    );
    let commit = |id| IpcRequest::IntentCommit {
        intent_id: id,
        proof: IntentProof::Acknowledged,
    };
    let marked = host.call(bus(1), commit(mark.intent_id)).await;
    assert!(code(&marked).is_none(), "{marked:?}");
    assert!(safety_number(&host, &peer).await.verified);

    let clear = review(
        host.call(
            bus(1),
            IpcRequest::from(friend::ClearVerification { peer: peer.clone() }),
        )
        .await,
    );
    assert_eq!(clear.kind, IntentKind::ClearVerification);
    let cleared = host.call(bus(1), commit(clear.intent_id)).await;
    assert!(code(&cleared).is_none(), "{cleared:?}");
    assert!(!safety_number(&host, &peer).await.verified);
}

/// Answer `answer`, committing its review when it is one.
async fn settle(host: &Host, answer: IpcResponse) -> IpcResponse {
    use rekindle_types::intent::{IntentProof, ProofRequired};
    let IpcResponse::IntentRequired(held) = answer else {
        return answer;
    };
    let proof = match held.proof {
        ProofRequired::Acknowledge => IntentProof::Acknowledged,
        _ => IntentProof::Commit,
    };
    host.call(
        bus(1),
        IpcRequest::IntentCommit {
            intent_id: held.intent_id,
            proof,
        },
    )
    .await
}

async fn dm_rows(host: &Host, peer: &str) -> Vec<rekindle_types::dto::dm::DmMessage> {
    let answer = host
        .call(
            bus(1),
            IpcRequest::from(dm::History {
                peer_key: peer.into(),
                limit: 50,
                before: None,
            }),
        )
        .await;
    messages_of(read::<dm::History>(answer).expect("the history"))
}

/// A send commits its row to the outbox and answers at once, offline too
/// (plan E2.5, D22): one row, `queued`. A manual Retry is only for a failed
/// row (U-3): a queued one is refused and no new row is stored, and an id
/// we never sent is not found.
#[tokio::test]
async fn a_send_commits_queued_and_a_resend_stores_none() {
    use rekindle_types::message::SendState;
    let dir = tempfile::tempdir().unwrap();
    let (host, peer) = ann_with_rotated_verified_friend(&dir).await;
    let send = IpcRequest::from(dm::Send {
        peer_key: peer.clone(),
        body: "once".into(),
        reply_to: None,
        draft: None,
    });
    let answer = settle(&host, host.call(bus(1), send).await).await;
    assert!(code(&answer).is_none(), "{answer:?}");
    let rows = dm_rows(&host, &peer).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].send_state, SendState::Queued);
    let message_id = rows[0].message_id.clone().unwrap();

    let resend = IpcRequest::from(outbox::Retry {
        client_id: message_id.clone(),
    });
    let answer = settle(&host, host.call(bus(1), resend).await).await;
    assert!(code(&answer).is_some(), "{answer:?}");
    let after = dm_rows(&host, &peer).await;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].message_id.as_deref(), Some(message_id.as_str()));
    assert_eq!(after[0].send_state, SendState::Queued);

    let unknown = IpcRequest::from(outbox::Retry {
        client_id: uuid::Uuid::nil().to_string(),
    });
    let answer = settle(&host, host.call(bus(1), unknown).await).await;
    assert!(code(&answer).is_some(), "{answer:?}");
}

/// The backend holds on `peer`'s reset request.
fn reset_holds(host: &Host, peer: &str) -> usize {
    let count = std::cell::Cell::new(0);
    host.ctx.intents.retain_held(|held_by, action| {
        if held_by.conn.is_none()
            && matches!(action, IpcRequest::Friend(FriendRequest::ResetAccept(friend::ResetAccept { public_key })) if public_key == peer)
        {
            count.set(count.get() + 1);
        }
        true
    });
    count.get()
}

/// A direct decline answers the friend's reset request, so the backend
/// hold on it goes too (plan audit D-4), even when the decline cannot
/// reach them.
#[tokio::test]
async fn a_direct_decline_releases_the_backend_reset_hold() {
    use rekindle_transport::operations::friend::{
        session_reset::IncomingReset, BackendHold, FriendHost,
    };
    let dir = tempfile::tempdir().unwrap();
    let (host, peer) = ann_with_rotated_verified_friend(&dir).await;
    let friends = crate::host::adapters::friends::HostFriends::of(&host.ctx);
    friends.stores().incoming_resets.lock().insert(
        peer.clone(),
        IncomingReset {
            reason: String::new(),
            requested_at: 1,
        },
    );
    friends
        .hold_backend_intent(BackendHold::SessionReset { peer: peer.clone() })
        .await
        .unwrap();
    assert_eq!(reset_holds(&host, &peer), 1);

    let decline = IpcRequest::from(friend::ResetDecline {
        public_key: peer.clone(),
    });
    settle(&host, host.call(bus(1), decline).await).await;
    assert_eq!(reset_holds(&host, &peer), 0);
}

/// Typing never opens a session, and nothing goes to a friend whose
/// verified key change is unacknowledged (plan audit R-4): after their
/// rotation there is no session with the new key, the draft report is
/// answered and sends nothing, and the change stays unacknowledged.
#[tokio::test]
async fn typing_to_a_rotated_verified_friend_sends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (host, peer) = ann_with_rotated_verified_friend(&dir).await;
    let typing = IpcRequest::from(dm::Typing {
        peer_key: peer.clone(),
        typing: true,
    });
    let answer = settle(&host, host.call(bus(1), typing).await).await;
    assert!(code(&answer).is_none(), "{answer:?}");
    assert!(safety_number(&host, &peer).await.changed);
    let owner: [u8; 32] = hex::decode(host.ctx.require_owner().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let address = rekindle_db::ratchet::PeerAddress::sole_device(
        hex::decode(&peer).unwrap().try_into().unwrap(),
    );
    let db = host.ctx.db.current().unwrap();
    assert!(!rekindle_db::ratchet::is_established(&db, &owner, &address)
        .await
        .unwrap());
}

/// A logout with a message still in the outbox names the pending work
/// (plan E2.5: `intent_facts::unsent` counts the outbox's unsettled rows).
#[tokio::test]
async fn a_logout_with_a_queued_message_reviews_its_pending_work() {
    use rekindle_types::intent::{Escalation, IntentKind};
    let dir = tempfile::tempdir().unwrap();
    let (host, peer) = ann_with_rotated_verified_friend(&dir).await;
    let none = crate::host::intent_select::select(
        &host.ctx,
        &IpcRequest::from(rekindle_ipc::protocol::identity::Logout),
        IntentKind::Logout,
    )
    .await
    .unwrap();
    assert_eq!(none.escalations.len(), 0, "{:?}", none.escalations);
    let send = IpcRequest::from(dm::Send {
        peer_key: peer,
        body: "later".into(),
        reply_to: None,
        draft: None,
    });
    let answer = settle(&host, host.call(bus(1), send).await).await;
    assert!(code(&answer).is_none(), "{answer:?}");
    let held = crate::host::intent_select::select(
        &host.ctx,
        &IpcRequest::from(rekindle_ipc::protocol::identity::Logout),
        IntentKind::Logout,
    )
    .await
    .unwrap();
    assert!(
        held.escalations
            .iter()
            .any(|e| matches!(e, Escalation::PendingWork { unsent: 1, .. })),
        "{:?}",
        held.escalations
    );
}

/// An agent holding every capability is still refused an upload and a
/// download: the Host would read or write a local file for it (plan E5.1).
/// An attachment's record passes the capability check.
#[tokio::test]
async fn an_agent_is_refused_a_local_file() {
    use rekindle_ipc::message::AgentType;
    use rekindle_ipc::protocol::{community::pins, AgentCapability, CommunityRequest, PinRequest};

    let dir = tempfile::tempdir().unwrap();
    let (host, _) = host_with_identity(&dir).await;
    let key = [0x42; 32];
    host.ctx.registry.write().await.register(
        "bot".into(),
        key,
        SecurityLevel::Agent,
        AgentType::Bot,
        AgentCapability::ALL.to_vec(),
    );
    let agent = Caller {
        conn: ConnId::Bus(9),
        clearance: SecurityLevel::Agent,
        verified_name: Some("bot".into()),
        static_key: Some(key),
    };
    let community = "VLD0:".to_owned() + &"A".repeat(43);
    let pins = |request| IpcRequest::Community(CommunityRequest::Pins(request));
    for request in [
        PinRequest::AttachmentUpload(pins::AttachmentUpload {
            community: community.clone(),
            channel_id: "c".into(),
            path: "/etc/hosts".into(),
        }),
        PinRequest::AttachmentDownload(pins::AttachmentDownload {
            community: community.clone(),
            channel_id: "c".into(),
            attachment_id: "ab".repeat(16),
            path: "/tmp/x".into(),
        }),
    ] {
        let answer = host.call(agent.clone(), pins(request)).await;
        match &answer {
            IpcResponse::Error {
                code: 403, message, ..
            } => {
                assert!(message.contains("no agent may send it"), "{message}");
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
    }
    let info = PinRequest::AttachmentInfo(pins::AttachmentInfo {
        community,
        channel_id: "c".into(),
        attachment_id: "ab".repeat(16),
    });
    let answer = host.call(agent, pins(info)).await;
    assert!(
        !matches!(&answer, IpcResponse::Error { message, .. } if message.contains("capabilities")),
        "{answer:?}"
    );
}

/// Finding 79: a person's confirm token is the fingerprint of the key acted
/// on, never our nickname, and a removed contact's nickname is gone.
#[tokio::test]
async fn a_person_is_confirmed_by_fingerprint_and_a_removal_drops_the_nickname() {
    let dir = tempfile::tempdir().unwrap();
    let (host, ann) = host_with_identity(&dir).await;
    let unlock = IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
        identity: ann.clone(),
        proof: rekindle_types::unlock::UnlockProof::Passphrase(
            rekindle_test_fixtures::PASSPHRASE.into(),
        ),
    });
    assert!(code(&host.call(Caller::shell(), unlock).await).is_none());
    let bob = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let fingerprint = rekindle_crypto::identity::key_fingerprint(&hex::decode(&bob).unwrap());
    let (owner, peer) = (ann.clone(), bob.clone());
    let db = host.ctx.db.current().unwrap();
    db.call(move |conn| {
        rekindle_db::repo::friends::insert_accepted(conn, &owner, &peer, "Bob", 1)?;
        rekindle_db::repo::friends::set_nickname(conn, &owner, &peer, Some("Mac buddy"))
    })
    .await
    .unwrap();
    let remove = IpcRequest::from(friend::Remove {
        public_key: bob.clone(),
    });
    let held = review(host.call(bus(1), remove).await);
    // Whatever class reviews it, a typed confirmation names the key.
    assert_eq!(held.subject.typed_name(), fingerprint);
    let typed = |text: &str| {
        IntentProof::Typed(text.into()).satisfies(ProofRequired::TypeSubject, &held.subject)
    };
    assert!(typed(&fingerprint));
    assert!(!typed("Mac buddy"), "the nickname is refused");
    // The friendship ends (the removal's own transaction, without a network).
    let (owner, peer) = (ann.clone(), bob.clone());
    db.call(move |conn| {
        let stream = format!("friend_handshake:{peer}");
        let row = rekindle_db::repo::outbox::NewRow {
            owner_key: &owner,
            stream: &stream,
            client_id: "unfriended",
            kind: "friend_handshake",
            payload: b"{}",
            next_at: 2,
            deadline: 9,
            depends_on: None,
            epoch: None,
        };
        rekindle_db::repo::friends::mark_removing(conn, &owner, &peer, &row)?;
        rekindle_db::repo::friends::names(conn, &owner, &peer)
    })
    .await
    .map(|names| assert_eq!(names.and_then(|n| n.0), None, "the nickname is gone"))
    .unwrap();
    let again = review(
        host.call(
            bus(1),
            IpcRequest::from(friend::Remove {
                public_key: bob.clone(),
            }),
        )
        .await,
    );
    assert_eq!(again.subject.typed_name(), fingerprint);
    assert!(matches!(
        &again.subject,
        rekindle_types::intent::Subject::Person {
            local_nickname: None,
            ..
        }
    ));
}
