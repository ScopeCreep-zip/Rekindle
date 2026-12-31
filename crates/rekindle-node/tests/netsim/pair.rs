//! The 1:1 steps the friend scenarios share: a request through an invite,
//! its acceptance, and the reads that show what each side holds.

use std::time::Duration;

use rekindle_ipc::protocol::{dm, friend};
use rekindle_netsim::Netsim;
use rekindle_types::dto::dm::DmMessage;
use rekindle_types::history_place::HistoryPage;
use rekindle_types::message::SendState;

use crate::harness::{eventually, SimNode};

/// How long a 1:1 step may take in simulated time.
pub const LIMIT: Duration = Duration::from_secs(180);

/// The node's unlocked identity.
pub fn key(node: &SimNode) -> String {
    node.public_key.clone().expect("an unlocked identity")
}

pub async fn friends(node: &SimNode) -> Vec<rekindle_types::dto::friends::Friend> {
    node.ask(friend::List).await
}

pub async fn is_accepted_friend(node: &SimNode, key: &str) -> bool {
    friends(node).await.iter().any(|f| {
        f.public_key == key
            && f.friendship_state == rekindle_types::friend::FriendshipState::Accepted
    })
}

pub async fn has_request_from(node: &SimNode, key: &str) -> bool {
    let requests: Vec<rekindle_types::dto::friends::PendingRequest> =
        node.ask(friend::Requests).await;
    requests.iter().any(|r| r.public_key == key)
}

/// `node`'s newest messages with `peer`, oldest first.
pub async fn dm_history(node: &SimNode, peer: &str) -> Vec<DmMessage> {
    let history = dm::History {
        peer_key: peer.to_string(),
        limit: 100,
        before: None,
    };
    match node.ask(history).await {
        HistoryPage::Messages { messages, .. } => messages,
        HistoryPage::Reset => panic!("node {}: the newest page was a reset", node.index),
    }
}

/// Whether `node` holds `body` from `peer`.
pub async fn holds_message(node: &SimNode, peer: &str, body: &str) -> bool {
    (dm_history(node, peer).await.iter()).any(|m| m.body == body && !m.is_own)
}

/// The state of `node`'s own `body` to `peer`, `None` when it sent none.
pub async fn own_state(node: &SimNode, peer: &str, body: &str) -> Option<SendState> {
    (dm_history(node, peer).await.into_iter())
        .find(|m| m.is_own && m.body == body)
        .map(|m| m.send_state)
}

/// Whether `node`'s own `body` to `peer` is in `state`.
pub async fn own_is(node: &SimNode, peer: &str, body: &str, state: SendState) -> bool {
    own_state(node, peer, body).await == Some(state)
}

/// Whether `node`'s own `body` to `peer` is settled by `peer`'s ack.
pub async fn delivered(node: &SimNode, peer: &str, body: &str) -> bool {
    own_is(node, peer, body, SendState::Delivered).await
}

pub async fn send(node: &SimNode, peer: &str, body: &str) {
    node.ask(dm::Send {
        peer_key: peer.to_string(),
        body: body.to_string(),
        reply_to: None,
        draft: None,
    })
    .await;
}

/// `requester` asks `target` through an invite of `target`'s; returns once
/// `target` holds the request.
pub async fn request(sim: &Netsim, requester: &SimNode, target: &SimNode) {
    let invite: rekindle_types::dto::friends::InviteCreated =
        target.ask(friend::InviteCreate).await;
    requester
        .ask(friend::AddFromInvite { invite: invite.url })
        .await;
    let from = key(requester);
    assert!(
        eventually(sim, LIMIT, || has_request_from(target, &from)).await,
        "node {} holds node {}'s request",
        target.index,
        requester.index
    );
}

/// `accepter` accepts `requester`'s request (its review committed).
pub async fn accept(accepter: &SimNode, requester: &SimNode) {
    accepter
        .ask(friend::Accept {
            public_key: key(requester),
        })
        .await;
}

/// `requester` asks and `accepter` accepts; both hold the friendship.
pub async fn befriend(sim: &Netsim, requester: &SimNode, accepter: &SimNode) {
    request(sim, requester, accepter).await;
    accept(accepter, requester).await;
    let theirs = key(accepter);
    assert!(eventually(sim, LIMIT, || is_accepted_friend(requester, &theirs)).await);
    assert!(is_accepted_friend(accepter, &key(requester)).await);
}

/// A message each way between `a` and `b`, each read by the other.
pub async fn talk(sim: &Netsim, a: &SimNode, b: &SimNode, tag: &str) {
    for (from, to) in [(a, b), (b, a)] {
        let body = format!("{tag}: {} to {}", from.index, to.index);
        send(from, &key(to), &body).await;
        let sender = key(from);
        assert!(
            eventually(sim, LIMIT, || holds_message(to, &sender, &body)).await,
            "node {} reads {body:?}",
            to.index
        );
    }
}

/// The records whose watched changes reached `reader` that carry no chain
/// retire mark yet: the writer's chain records among them (a record's
/// `HEAD` carries retire mark 0 until its first retire; a record whose
/// subkey 0 is no chain head is not a chain). A change comes
/// from the replica that held the watch (Veilid's ValueChanged is the
/// replica's RPC), not from the writer's node, or from the reader's own
/// catch-up inspection (`ChangeInspect`, plan E2.B S6).
pub fn unretired(sim: &rekindle_netsim::Netsim, reader: usize) -> Vec<String> {
    let prefix = format!("{reader}<-");
    let mut keys: Vec<String> = sim
        .trace()
        .of(reader)
        .filter_map(|e| {
            let rest = e.strip_prefix(prefix.as_str())?;
            let (_, key) = rest
                .split_once(" ValueChange ")
                .or_else(|| rest.split_once(" ChangeInspect "))?;
            Some(key.to_string())
        })
        .filter(|k| chain_mark(sim, k) == Some(0))
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

/// Talk until a watched change of `a`'s chain reaches `b` and return the
/// unretired records it names ([`unretired`]). `b`'s watch on the chain is
/// placed when `a`'s `StreamRecord` (the row naming her participant
/// record) reaches him; an entry landing before that is read by his hint
/// diff and reported by no change. On Veilid 0.5.8 a set lands
/// in 0.33-1.42 s, as fast as or faster than the hint (app message
/// 0.2-0.9 s), so which round's entry is the first one watched is a race;
/// each round's change comes at the replica's next watch tick. Four rounds
/// without one fail here: an empty list would leave the caller's retire
/// check with nothing to check.
pub async fn talk_until_watched(sim: &Netsim, a: &SimNode, b: &SimNode) -> Vec<String> {
    for round in 0..4 {
        talk(sim, a, b, &format!("watched {round}")).await;
        let reader = b.index;
        if eventually(sim, Duration::from_secs(15), || async {
            !unretired(sim, reader).is_empty()
        })
        .await
        {
            return unretired(sim, b.index);
        }
    }
    panic!(
        "no watched change of node {}'s chain reached node {} in four rounds",
        a.index, b.index
    );
}

/// Talk until `b` holds a watch, on at least one replica, of `a`'s chain
/// to him, and return its record: the one unretired chain record whose
/// `HEAD` `b` watches. A placed watch, not a delivered change: `b` may
/// already hold each head value when the replica's push arrives, and
/// Veilid drops a push not newer than the local copy (0.5.8
/// `watch_value.rs:2080-2263`). Four rounds without one fail here; two
/// such records fail too, rather than one being picked by order.
pub async fn watched_chain(sim: &Netsim, a: &SimNode, b: &SimNode) -> String {
    let reader = b.index;
    let held = || {
        sim.watched_by(reader)
            .into_keys()
            .filter(|k| chain_mark(sim, k) == Some(0))
            .filter(|k| {
                sim.watched_subkeys(reader, k)
                    .contains(&rekindle_types::dht_layout::dm_participant::HEAD)
            })
            .collect::<Vec<String>>()
    };
    for round in 0..4 {
        talk(sim, a, b, &format!("watched {round}")).await;
        if eventually(sim, Duration::from_secs(15), || {
            let found = !held().is_empty();
            async move { found }
        })
        .await
        {
            let mut keys = held();
            assert_eq!(
                keys.len(),
                1,
                "node {reader} watches exactly one unretired chain: {keys:?}"
            );
            return keys.remove(0);
        }
    }
    panic!(
        "node {} held no watch of node {}'s chain in four rounds",
        b.index, a.index
    );
}

/// Whether `key` holds a chain `HEAD` on the network with no retire mark
/// yet.
pub fn unretired_chain(sim: &rekindle_netsim::Netsim, key: &str) -> bool {
    chain_mark(sim, key) == Some(0)
}

/// Whether one of `keys` now carries a retire mark: the writer's chain is
/// retired on the network.
pub fn retired(sim: &rekindle_netsim::Netsim, keys: &[String]) -> bool {
    keys.iter()
        .any(|k| chain_mark(sim, k).is_some_and(|mark| mark > 0))
}

/// The retire mark in `key`'s chain `HEAD` on the network, `None` when it
/// holds no chain head.
fn chain_mark(sim: &rekindle_netsim::Netsim, key: &str) -> Option<u64> {
    use rekindle_types::dht_layout::dm_participant;
    let head = sim.network_get(key, dm_participant::HEAD)?;
    rekindle_codec::capnp_codec::chain::decode_chain_head(&head.data)
        .ok()
        .flatten()
        .map(|h| h.retired_through)
}
