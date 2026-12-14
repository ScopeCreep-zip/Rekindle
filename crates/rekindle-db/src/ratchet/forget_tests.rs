//! Ending sessions (defect 83): archived at a re-admission (#124), the
//! one an init opened, one device's row only, and the group bound read and
//! deleted in one transaction.

use rusqlite::params;

use super::super::tests::{initiate, receive, send, AD_EXTRA};
use super::super::{accept_init, Reinitiation};
use super::*;
use crate::test_support::Party;

/// Bob accepts Alice's first message; the init it came in.
async fn accepted(alice: &Party, bob: &Party) -> rekindle_crypto::signal::PreKeyInit {
    let init = initiate(alice, bob, b"hello").await;
    accept_init(
        &bob.db,
        &bob.local,
        &alice.address(),
        init.clone(),
        Reinitiation::Refused,
        AD_EXTRA,
        0x0001,
        None,
    )
    .await
    .unwrap();
    init
}

/// A re-admission archives every session, our unanswered init's and an
/// answered one's alike (#124): the row stays, nothing is active, and a
/// late message of the peer's still decrypts in place.
#[tokio::test]
async fn a_re_admission_archives_every_session_and_a_late_message_still_opens() {
    let (alice, bob) = (Party::new(1), Party::new(2));
    assert!(
        !archive_previous_admission(&alice.db, &alice.local, &bob.address())
            .await
            .unwrap(),
        "nothing to archive"
    );
    accepted(&alice, &bob).await;
    let reply = send(&bob, &alice, b"hi").await;
    receive(&alice, &bob, reply).await.unwrap();
    let late = send(&bob, &alice, b"leave").await;
    assert!(
        archive_previous_admission(&alice.db, &alice.local, &bob.address())
            .await
            .unwrap()
    );
    assert_eq!(alice.count("ratchet_sessions").await, 1, "kept, archived");
    let owner = alice.local.owner();
    assert!(
        !super::super::has_session(&alice.db, &owner, &bob.address())
            .await
            .unwrap(),
        "nothing active to send on"
    );
    receive(&alice, &bob, late)
        .await
        .expect("decrypts in place");
    assert!(
        !super::super::has_session(&alice.db, &owner, &bob.address())
            .await
            .unwrap(),
        "and stays archived"
    );
}

#[tokio::test]
async fn forget_opened_by_ends_only_that_inits_session() {
    let (alice, bob) = (Party::new(1), Party::new(2));
    let init = accepted(&alice, &bob).await;
    assert!(
        !forget_opened_by(&bob.db, &bob.local, &alice.address(), [9; 32])
            .await
            .unwrap()
    );
    assert_eq!(bob.count("ratchet_sessions").await, 1);
    assert!(
        forget_opened_by(&bob.db, &bob.local, &alice.address(), init.base_key)
            .await
            .unwrap()
    );
    assert_eq!(bob.count("ratchet_sessions").await, 0);
}

/// A record emptied for one device deletes that device's row only.
#[tokio::test]
async fn an_emptied_record_deletes_only_its_own_devices_row() {
    let (alice, bob) = (Party::new(1), Party::new(2));
    let init = accepted(&alice, &bob).await;
    bob.db
        .call(|c| {
            c.execute(
                "INSERT INTO ratchet_sessions \
                 SELECT owner_key, peer_identity, 'other-device', record, updated_at \
                 FROM ratchet_sessions",
                [],
            )
        })
        .await
        .unwrap();
    assert!(
        forget_opened_by(&bob.db, &bob.local, &alice.address(), init.base_key)
            .await
            .unwrap()
    );
    assert_eq!(
        bob.scalar("SELECT count(*) FROM ratchet_sessions WHERE peer_device = 'other-device'")
            .await,
        1,
        "another device's session is not this record's"
    );
    assert_eq!(bob.count("ratchet_sessions").await, 1);
}

/// What `forget_unshared` reads, for Bob about Alice.
struct Bound {
    owner: String,
    peer: String,
}

impl Bound {
    fn of(bob: &Party, alice: &Party) -> Self {
        Self {
            owner: identity_text(&bob.local.owner()),
            peer: identity_text(&alice.local.owner()),
        }
    }

    async fn run(&self, bob: &Party, invited: bool) -> bool {
        forget_unshared(
            &bob.db,
            self.owner.clone(),
            self.peer.clone(),
            Box::new(move |_| invited),
        )
        .await
        .unwrap()
    }

    async fn exec(&self, bob: &Party, sql: &'static str) {
        let (owner, peer) = (self.owner.clone(), self.peer.clone());
        bob.db
            .call(move |c| c.execute(sql, params![owner, peer]))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn the_bound_never_ends_an_unmarked_peers_session() {
    let (alice, bob) = (Party::new(1), Party::new(2));
    accepted(&alice, &bob).await;
    let bound = Bound::of(&bob, &alice);
    assert!(!bound.run(&bob, false).await, "no group opened it");
    assert_eq!(bob.count("ratchet_sessions").await, 1);

    bound
        .exec(
            &bob,
            "INSERT INTO group_dm_peers (owner_key, peer) VALUES (?1, ?2)",
        )
        .await;
    bound
        .exec(
            &bob,
            "INSERT INTO friends (owner_key, public_key, added_at, friendship_state) \
             VALUES (?1, ?2, 0, 'pending_out')",
        )
        .await;
    bound
        .exec(
            &bob,
            "DELETE FROM friends WHERE owner_key = ?1 AND public_key = ?2",
        )
        .await;
    assert!(!bound.run(&bob, false).await, "who was a friend: never");
    assert_eq!(bob.count("ratchet_sessions").await, 1);
}

#[tokio::test]
async fn the_bound_keeps_a_session_anything_shared_still_needs() {
    let (alice, bob) = (Party::new(1), Party::new(2));
    accepted(&alice, &bob).await;
    let bound = Bound::of(&bob, &alice);
    bound
        .exec(
            &bob,
            "INSERT INTO group_dm_peers (owner_key, peer) VALUES (?1, ?2)",
        )
        .await;

    bound
        .exec(
            &bob,
            "INSERT INTO group_dm_invites (owner_key, group_id, from_key, invite, received_at) \
             VALUES (?1, '11111111111111111111111111111111', ?2, x'00', 0)",
        )
        .await;
    assert!(!bound.run(&bob, true).await, "a held invite lists them");
    bound
        .exec(
            &bob,
            "DELETE FROM group_dm_invites WHERE owner_key = ?1 AND ?2 = ?2",
        )
        .await;
    bound
        .exec(
            &bob,
            "INSERT INTO group_dms (owner_key, group_id, name, roster, epoch, created_at) \
             VALUES (?1, '00000000000000000000000000000000', 'g', \
                     json_array(json_object('identity', ?2)), 0, 0)",
        )
        .await;
    assert!(!bound.run(&bob, false).await, "a held roster names them");
    bound
        .exec(
            &bob,
            "DELETE FROM group_dms WHERE owner_key = ?1 AND ?2 = ?2",
        )
        .await;
    bound
        .exec(
            &bob,
            "INSERT INTO outbox (owner_key, stream, stream_seq, client_id, kind, payload, \
                                 state, next_at, deadline) \
             VALUES (?1, 'friend_handshake:' || ?2, 1, 'c1', 'friend_handshake', x'00', \
                     'queued', 0, 0)",
        )
        .await;
    assert!(
        !bound.run(&bob, false).await,
        "a handshake row to them is queued"
    );
    assert_eq!(bob.count("ratchet_sessions").await, 1);
    assert_eq!(bob.count("group_dm_peers").await, 1);

    bound
        .exec(&bob, "DELETE FROM outbox WHERE owner_key = ?1 AND ?2 = ?2")
        .await;
    assert!(bound.run(&bob, false).await, "nothing shared: ended");
    assert_eq!(bob.count("ratchet_sessions").await, 0);
    assert_eq!(
        bob.count("group_dm_peers").await,
        0,
        "the mark goes with them"
    );
}

#[tokio::test]
async fn explicit_session_retirement_revokes_only_the_matching_dispatch_binding() {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    for operation in ["archive", "drop_init", "forget", "forget_opened_by"] {
        let (alice, bob) = (Party::new(1), Party::new(2));
        let init = accepted(&alice, &bob).await;
        let (local, remote) = if operation == "drop_init" {
            (&alice, &bob)
        } else {
            (&bob, &alice)
        };
        let peer = remote.address();
        let permit = Arc::new(AtomicBool::new(true));
        let unrelated = Arc::new(AtomicBool::new(true));
        local
            .db
            .bind_session_dispatch(&hex::encode(peer.identity), &permit);
        local.db.bind_session_dispatch(&"a7".repeat(32), &unrelated);
        assert!(local.db.session_dispatch_allowed(&permit));
        match operation {
            "archive" => assert!(archive_previous_admission(&local.db, &local.local, &peer)
                .await
                .unwrap()),
            "drop_init" => assert!(super::super::discard_pending_init(
                &local.db,
                &local.local.owner(),
                &peer,
                rekindle_crypto::signal::prekey_record::base_key_hash(&init.base_key),
                local.local.now_ms,
            )
            .await
            .unwrap()),
            "forget" => forget(&local.db, &local.local.owner(), &peer.identity)
                .await
                .unwrap(),
            "forget_opened_by" => {
                assert!(
                    forget_opened_by(&local.db, &local.local, &peer, init.base_key)
                        .await
                        .unwrap()
                );
            }
            _ => unreachable!(),
        }
        assert!(!local.db.session_dispatch_allowed(&permit), "{operation}");
        assert!(local.db.session_dispatch_allowed(&unrelated), "{operation}");
    }
}
