//! A call our own transport rejects before dispatch (Veilid's
//! `InvalidArgument`, [`Fault::RejectAppCalls`]) can never be sent: its
//! handshake row settles, never wedged and never retried forever. Where a
//! durable copy went beside the call (the requester's reply inbox), the
//! peer is reached through it and nothing shows as failed; it is not
//! "undelivered" because one of its two paths was refused.

use rekindle_netsim::Fault;
use rekindle_types::subscription_events::FriendEvent;

use crate::harness::{eventually, start};
use crate::pair::{accept, friends, is_accepted_friend, key, request, talk, LIMIT};

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_accept_whose_call_is_rejected_reaches_the_requester_through_its_reply_inbox() {
    let (sim, mut nodes) = start(2, 191).await;
    for (node, name) in nodes.iter_mut().zip(["Rae", "Ann"]) {
        node.unlock_new_identity(name).await;
    }
    let (rae, ann) = (key(&nodes[0]), key(&nodes[1]));
    request(&sim, &nodes[0], &nodes[1]).await;
    sim.fault(Fault::RejectAppCalls {
        node: 1,
        rejecting: true,
    });
    accept(&nodes[1], &nodes[0]).await;
    assert!(
        eventually(&sim, LIMIT, || is_accepted_friend(&nodes[0], &ann)).await,
        "Ann's accept reaches Rae through the reply inbox"
    );
    let row = friends(&nodes[1])
        .await
        .into_iter()
        .find(|f| f.public_key == rae)
        .expect("Rae's row");
    assert_eq!(row.handshake_error, None, "nothing shows as failed");
    sim.fault(Fault::RejectAppCalls {
        node: 1,
        rejecting: false,
    });
    talk(&sim, &nodes[0], &nodes[1], "after the rejected call").await;
}

/// A friend code's request whose call is rejected before dispatch and
/// whose durable copy cannot be written either was never sent: the row
/// settles and the requester's friend row shows "couldn't send", published
/// as failed, never left showing a request on its way.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_code_request_with_no_path_left_shows_it_could_not_be_sent() {
    use rekindle_netsim::Writes;

    let (sim, mut nodes) = start(2, 193).await;
    for (node, name) in nodes.iter_mut().zip(["Rae", "Ann"]) {
        node.unlock_new_identity(name).await;
    }
    let ann = key(&nodes[1]);
    let (code, slot) = crate::code_request_durable::issue(&sim, &nodes[1]).await;
    sim.fault(Fault::RejectAppCalls {
        node: 0,
        rejecting: true,
    });
    sim.fault(Fault::WriteFails {
        node: 0,
        of: Writes::Record(slot),
    });
    let events = nodes[0].events().await;
    crate::code_request_durable::add(&nodes[0], &code).await;
    assert!(
        eventually(&sim, LIMIT, || async { events.count(&ann, failed) == 1 }).await,
        "the failure is published"
    );
    let row = friends(&nodes[0])
        .await
        .into_iter()
        .find(|f| f.public_key == ann)
        .expect("Ann's row");
    assert_eq!(row.handshake_error.as_deref(), Some("couldn't send"));
    assert!(!row.handshake_retrying, "not shown as on its way");
}

fn failed(event: &FriendEvent) -> Option<&str> {
    match event {
        FriendEvent::HandshakeFailed { peer_key, .. } => Some(peer_key),
        _ => None,
    }
}
