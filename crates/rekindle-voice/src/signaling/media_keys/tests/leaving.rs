//! Media keys once our leave of the session began (plan C7.27, #125): a
//! key queued before the leave is never dispatched after it, and none is
//! queued once it began, whatever the session's cleanup is still doing.

use super::*;

/// The tasks `on_peer_added` spawned ran to their end; no outbox pass yet.
async fn queued_without_a_pass(peer: &Arc<Peer>) {
    while !peer.scope.is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
}

/// A key row queued before our leave began, its session's cleanup still
/// pending (nothing discarded it), settles unsent at its next attempt: the
/// recipient is never called after the leave.
#[tokio::test(start_paused = true)]
async fn a_key_queued_before_the_leave_is_never_sent_after_it() {
    let net = net();
    let alice = Peer::new(&net, 1, false);
    let bob = Peer::new(&net, 2, false);
    alice.roster(&[&bob]).await;
    bob.roster(&[&alice]).await;

    on_peer_added(
        &alice.deps(),
        COMMUNITY,
        CHANNEL,
        &alice.transport,
        &bob.id(),
    )
    .await;
    queued_without_a_pass(&alice).await;
    assert_eq!(alice.queued(), 1, "the joiner's key is queued");

    alice.transport.lock().await.begin_leave();
    alice.settle().await;

    assert_eq!(alice.queued(), 0, "the row settled");
    assert_eq!(
        alice.take_calls(),
        Vec::<(String, u64)>::new(),
        "no key reaches a peer once our leave began"
    );
    let ours = alice.sender_keys().send_key(Instant::now());
    assert_eq!(alice.held_by(&bob, ours.index), None);
}

/// Once our leave began, a key the session would deliver is not queued.
#[tokio::test(start_paused = true)]
async fn no_key_is_queued_once_the_leave_began() {
    let net = net();
    let alice = Peer::new(&net, 1, false);
    let bob = Peer::new(&net, 2, false);
    alice.roster(&[&bob]).await;
    bob.roster(&[&alice]).await;

    alice.transport.lock().await.begin_leave();
    on_peer_added(
        &alice.deps(),
        COMMUNITY,
        CHANNEL,
        &alice.transport,
        &bob.id(),
    )
    .await;
    queued_without_a_pass(&alice).await;

    assert_eq!(alice.queued(), 0, "nothing queued after the leave began");
    alice.settle().await;
    assert_eq!(alice.take_calls(), Vec::<(String, u64)>::new());
}
