use std::sync::Arc;

use rekindle_ipc::protocol::IpcRequest;
use rekindle_ipc::{Caller, HostApi};

use super::*;
use crate::host::{claim, Host, HostConfig, HostStores, TransportSource};

/// A host on one simulated node, with an identity unlocked and `peer`
/// an accepted friend.
async fn host_on_sim(dir: &tempfile::TempDir, peer: &str) -> (rekindle_netsim::Netsim, Arc<Host>) {
    let (sim, mut nodes) = rekindle_netsim::Netsim::nodes(1, 81);
    let node = nodes.remove(0);
    let root = rekindle_db::paths::DataRoot::under(dir.path());
    let storage_dir = root.data.join("veilid").display().to_string();
    let host = Host::start(HostConfig {
        root: claim(root).unwrap(),
        stores: HostStores::default(),
        transport: TransportSource::Ports {
            config: rekindle_types::config::TransportConfig {
                storage_dir,
                ..Default::default()
            },
            ports: node.ports,
            events: node.events,
        },
        serve_bus: false,
        clock: Arc::clone(&node.clock) as Arc<dyn rekindle_utils::Clock>,
        rng: Arc::clone(&node.rng) as Arc<dyn rekindle_utils::RandomSource>,
        idle: Arc::clone(&node.idle) as Arc<dyn rekindle_utils::IdleSource>,
        server_query: std::sync::Arc::new(rekindle_game_detect::server_query::UdpServerQuery),
        shell: None,
    })
    .await
    .unwrap();
    let _pump = sim.start();
    sim.quiesce().await;
    let created = host
        .call(
            Caller::shell(),
            IpcRequest::IdentityCreate {
                display_name: Some("Ann".into()),
                passphrase: rekindle_test_fixtures::PASSPHRASE.into(),
            },
        )
        .await;
    assert!(
        !matches!(created, rekindle_ipc::protocol::IpcResponse::Error { .. }),
        "{created:?}"
    );
    let owner = host.ctx.require_owner().unwrap();
    let p = peer.to_string();
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| rekindle_db::repo::friends::insert_accepted(conn, &owner, &p, "Bob", 1))
        .await
        .unwrap();
    (sim, host)
}

/// Two concurrent first frames to one peer create one participant
/// record: one creates it, the other awaits it and uses it.
#[tokio::test]
async fn concurrent_first_sends_create_one_record() {
    let dir = tempfile::tempdir().unwrap();
    let peer = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let (_sim, host) = host_on_sim(&dir, &peer).await;
    let friends = HostFriends::of(&host.ctx);
    assert!(friends
        .held_participant_writer(&peer)
        .await
        .unwrap()
        .is_none());
    // Each racer holds the conversation's gate, as every caller must.
    let gated = || async {
        let gate = ParticipantGate::lock(&friends, &peer).await;
        writer(&friends, &gate).await
    };
    let (a, b) = tokio::join!(gated(), gated());
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.record_key, b.record_key);
    assert_eq!(usize::from(a.created) + usize::from(b.created), 1);
    let held = friends
        .held_participant_writer(&peer)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(held.record_key, a.record_key);
    assert!(!held.created);
}

/// The record is made without the network (our DHT offline), and is on
/// the network once published, before its key is sent: its `HEAD` holds
/// the empty head. Veilid creates a record locally and writes nothing
/// (0.5.8 `create_record.rs`), so a peer opening a participant record
/// nobody wrote got `KeyNotFound` ("participant record not opened;
/// retried").
#[tokio::test]
async fn a_record_made_offline_is_on_the_network_before_its_key_is_sent() {
    use rekindle_types::dht_layout::dm_participant;
    let dir = tempfile::tempdir().unwrap();
    let peer = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let (sim, host) = host_on_sim(&dir, &peer).await;
    let friends = HostFriends::of(&host.ctx);
    sim.fault(rekindle_netsim::Fault::DhtOffline {
        node: 0,
        offline: true,
    });
    let created = {
        let gate = ParticipantGate::lock(&friends, &peer).await;
        writer(&friends, &gate).await
    }
    .unwrap();
    assert!(created.created);
    assert!(
        rekindle_transport::operations::dm::stream::publish(&friends, &peer, &created.record_key)
            .await
            .is_err(),
        "the key is not sent while the record cannot land"
    );
    sim.fault(rekindle_netsim::Fault::DhtOffline {
        node: 0,
        offline: false,
    });
    rekindle_transport::operations::dm::stream::publish(&friends, &peer, &created.record_key)
        .await
        .expect("the record lands");
    let head = sim
        .network_get(&created.record_key, dm_participant::HEAD)
        .expect("the participant record is on the network");
    assert!(
        rekindle_codec::capnp_codec::chain::decode_chain_head(&head.data)
            .unwrap()
            .is_none(),
        "its HEAD is the empty head"
    );
}

fn saved_writer(friends: &HostFriends, peer: &str) -> Option<String> {
    saved(friends, peer).unwrap().map(|entry| entry.record_key)
}

/// A friend we hold no session with is removed untold, at once
/// (`forget_untold`): our writer goes with the row, and no record is made
/// for them after it (defect 53).
#[tokio::test]
async fn removing_a_friend_with_no_session_forgets_the_writer_and_makes_none() {
    let dir = tempfile::tempdir().unwrap();
    let peer = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let (_sim, host) = host_on_sim(&dir, &peer).await;
    let friends = HostFriends::of(&host.ctx);
    let ours = {
        let gate = ParticipantGate::lock(&friends, &peer).await;
        writer(&friends, &gate).await
    }
    .unwrap();
    assert_eq!(saved_writer(&friends, &peer), Some(ours.record_key));
    // The removal itself; the intent gate in front of it is not under test.
    rekindle_transport::operations::friend::remove(&friends, &peer)
        .await
        .unwrap();
    assert_eq!(saved_writer(&friends, &peer), None, "the writer went");
    assert!(
        matches!(
            {
                let gate = ParticipantGate::lock(&friends, &peer).await;
                writer(&friends, &gate).await
            },
            Err(FriendError::NotFound(_))
        ),
        "no record is made for a forgotten friend"
    );
    assert_eq!(saved_writer(&friends, &peer), None, "and none was saved");
}

/// A friend we are removing gets no record: `writer` refuses before it
/// creates or saves anything, so an entry appended after the removal
/// fails (defect 53).
#[tokio::test]
async fn a_removing_friend_gets_no_record() {
    let dir = tempfile::tempdir().unwrap();
    let peer = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let (_sim, host) = host_on_sim(&dir, &peer).await;
    let friends = HostFriends::of(&host.ctx);
    let owner = host.ctx.require_owner().unwrap();
    let p = peer.clone();
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            rekindle_db::repo::friends::set_state(
                conn,
                &owner,
                &p,
                rekindle_types::friend_store::FriendshipState::Removing,
            )
        })
        .await
        .unwrap();
    assert!(matches!(
        {
            let gate = ParticipantGate::lock(&friends, &peer).await;
            writer(&friends, &gate).await
        },
        Err(FriendError::NotFound(_))
    ));
    assert_eq!(saved_writer(&friends, &peer), None, "nothing was saved");
}

/// A forget that runs late (expiry awaits the unwatch before it) keeps a
/// writer the conversation holds again by then: `forget_ended` forgets
/// under the gate only a conversation that ended, so a re-request's fresh
/// writer is never deleted by the earlier ending's forget (finding 3).
#[tokio::test]
async fn a_late_forget_keeps_the_writer_of_a_conversation_that_goes_on() {
    use rekindle_transport::operations::friend::forget_ended;
    let dir = tempfile::tempdir().unwrap();
    let peer = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let (_sim, host) = host_on_sim(&dir, &peer).await;
    let friends = HostFriends::of(&host.ctx);
    let ours = {
        let gate = ParticipantGate::lock(&friends, &peer).await;
        writer(&friends, &gate).await
    }
    .unwrap();
    forget_ended(&friends, &peer).await;
    assert_eq!(
        saved_writer(&friends, &peer),
        Some(ours.record_key),
        "an accepted friend's writer stays"
    );
    let (owner, p) = (host.ctx.require_owner().unwrap(), peer.clone());
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            rekindle_db::repo::friends::set_state(
                conn,
                &owner,
                &p,
                rekindle_types::friend_store::FriendshipState::Removing,
            )
        })
        .await
        .unwrap();
    forget_ended(&friends, &peer).await;
    assert_eq!(saved_writer(&friends, &peer), None, "an ended one's goes");
}

/// A writer left in the vault after its friend's row went (a crash between
/// the row's delete and the forget, a forget a locked vault skipped, a
/// creation whose store failed after the save) is forgotten when the
/// outbox starts (`sweep`), as is a left group's; a friend's writer and a
/// held group chain's stay (finding 3, #113 invariant I4).
#[tokio::test]
async fn the_sweep_forgets_only_the_writers_of_ended_conversations() {
    let dir = tempfile::tempdir().unwrap();
    let gone = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let (_sim, host) = host_on_sim(&dir, &gone).await;
    let friends = HostFriends::of(&host.ctx);
    let kept = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let (owner, k) = (host.ctx.require_owner().unwrap(), kept.clone());
    let db = host.ctx.db.current().unwrap();
    db.call(move |conn| rekindle_db::repo::friends::insert_accepted(conn, &owner, &k, "Cy", 2))
        .await
        .unwrap();
    let left = {
        let gate = ParticipantGate::lock(&friends, &gone).await;
        writer(&friends, &gate).await
    }
    .unwrap();
    let friend = {
        let gate = ParticipantGate::lock(&friends, &kept).await;
        writer(&friends, &gate).await
    }
    .unwrap();
    // A group we hold, and one we left (its row gone, its writer not).
    let (group, gone_group) = (hex::encode([7u8; 16]), hex::encode([8u8; 16]));
    {
        let guard = host.ctx.vault.lock();
        let entry = OwnerEntry {
            record_key: left.record_key.clone(),
            keypair: left.writer.clone(),
        };
        for id in [&group, &gone_group] {
            owner_keys::persist_participant_owner(guard.as_ref().unwrap(), id, &entry).unwrap();
        }
    }
    let (owner, held) = (host.ctx.require_owner().unwrap(), group.clone());
    db.call(move |conn| {
        rekindle_db::repo::group_dms::insert(
            conn,
            &owner,
            &rekindle_db::repo::group_dms::GroupDmRow {
                group_id: held,
                name: "held".into(),
                roster: Vec::new(),
                epoch: 0,
                created_at: 1,
                origin_peer: None,
                favourite: false,
            },
        )
    })
    .await
    .unwrap();
    let (owner, g) = (host.ctx.require_owner().unwrap(), gone.clone());
    db.call(move |conn| rekindle_db::repo::friends::forget(conn, &owner, &g))
        .await
        .unwrap();
    assert_eq!(
        saved_writer(&friends, &gone),
        Some(left.record_key.clone()),
        "left behind"
    );
    sweep(&friends).await;
    assert_eq!(
        saved_writer(&friends, &gone),
        None,
        "the ended conversation's went"
    );
    assert_eq!(
        saved_writer(&friends, &kept),
        Some(friend.record_key),
        "the friend's stays"
    );
    assert_eq!(
        saved_writer(&friends, &group),
        Some(left.record_key),
        "the held group chain's stays"
    );
    assert_eq!(
        saved_writer(&friends, &gone_group),
        None,
        "a left group's went (I4)"
    );
}

/// Expiry across a late insert (finding 7 of the third #113 review): a
/// stale request of ours stored after the expiry read its due requests
/// (whose gates it then holds) is not expired under no gate. The database
/// runs its calls in order, so the insert lands between the expiry's read
/// and its delete every time; the request waits for the next tick.
#[tokio::test]
async fn an_expiry_expires_only_the_requests_it_read() {
    let dir = tempfile::tempdir().unwrap();
    let peer = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let (_sim, host) = host_on_sim(&dir, &peer).await;
    let friends = HostFriends::of(&host.ctx);
    let late = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let db = host.ctx.db.current().unwrap();
    let (owner, l) = (host.ctx.require_owner().unwrap(), late.clone());
    let insert = db.call(move |conn| {
        rekindle_db::repo::friends::insert_pending_out(conn, &owner, &l, "Late", 1).map(drop)
    });
    let (expired, inserted) = tokio::join!(
        rekindle_transport::operations::friend::expire_stale_requests(&friends),
        insert
    );
    expired.unwrap();
    inserted.unwrap();
    let (owner, l) = (host.ctx.require_owner().unwrap(), late.clone());
    let kept = db
        .call(move |conn| rekindle_db::repo::friends::is_pending_out(conn, &owner, &l))
        .await
        .unwrap();
    assert!(
        kept,
        "the request stored after the read was not expired without its gate"
    );
}

/// `peer`'s friend request, held for our answer.
async fn hold_request(host: &Host, peer: &str) {
    let (owner, p) = (host.ctx.require_owner().unwrap(), peer.to_string());
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            let request = rekindle_db::repo::pending_requests::Incoming {
                public_key: &p,
                display_name: "Cy",
                message: "hi",
                received_at: 1,
                profile_dht_key: "",
                route_blob: &[],
                mailbox_dht_key: "",
                invite_id: None,
                reply_inbox_key: "r",
                reply_writer: "w",
                chain_record_key: "",
            };
            rekindle_db::repo::pending_requests::upsert(conn, &owner, &request).map(drop)
        })
        .await
        .unwrap();
}

/// Block across an accept (defect 65), the window forced with no timing:
/// the accept is polled once by hand, so its read of the request (its
/// first database call) is queued; the block is then driven while the
/// accept waits unpolled, and the accept finishes after. The database runs
/// calls in order, so the accept's read always precedes the block. Before
/// #113 the block committed at once and the accept then stored a friend
/// from the request it had read; now the accept holds the conversation's
/// gate from that read, the block waits for it, and the block wins.
#[tokio::test]
async fn a_block_across_an_accept_leaves_no_friendship() {
    use std::future::Future as _;
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let peer = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    let (_sim, host) = host_on_sim(&dir, &peer).await;
    let friends = HostFriends::of(&host.ctx);
    let cy = hex::encode(rekindle_crypto::Identity::generate().public_key_bytes());
    hold_request(&host, &cy).await;
    let mut accepting = Box::pin(rekindle_transport::operations::friend::accept(
        &friends, &cy,
    ));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(
        accepting.as_mut().poll(&mut cx).is_pending(),
        "the accept waits on its read of the request"
    );
    let mut blocking = Box::pin(rekindle_transport::operations::friend::block(&friends, &cy));
    // Long enough for a block that waits on nothing to commit; one that
    // waits on the accept's gate stays waiting (the order is forced).
    assert!(
        tokio::time::timeout(Duration::from_secs(2), &mut blocking)
            .await
            .is_err(),
        "the block waits on the accept's gate"
    );
    // Both finish: neither an accept failing early nor a block that never
    // ran can pass for the order.
    let (accepted, blocked_out) = tokio::join!(accepting, blocking);
    accepted.expect("the accept, which went first, applies");
    blocked_out.expect("the block applies after it");
    let (owner, c) = (host.ctx.require_owner().unwrap(), cy.clone());
    let (friend, blocked) = host
        .ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            Ok((
                rekindle_db::repo::friends::load_all(conn, &owner)?
                    .into_iter()
                    .any(|f| f.public_key == c),
                rekindle_db::repo::blocked::is_blocked(conn, &owner, &c)?,
            ))
        })
        .await
        .unwrap();
    assert!(blocked, "blocked");
    assert!(!friend, "not a friend");
}
