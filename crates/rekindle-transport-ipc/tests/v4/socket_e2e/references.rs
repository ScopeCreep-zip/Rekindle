//! A transfer offered by naming its content (STREAM_REFERENCE), over a
//! real socket: the receiving application says whether it holds the
//! content. Held, the transfer is delivered with nothing sent; not held,
//! the sender is refused with the application's reason and sends in full.
//! Content withdrawn (CHANNEL_REVOKE) reaches the peer's application.
//! Observed only at the two applications' boundaries.

use rekindle_transport_ipc::v4::client::{BulkError, Inbound};
use rekindle_transport_ipc::v4::wire::failure::FailureCode;

use super::harness::*;

const HELD: [u8; 32] = [0x5C; 32];
const NOT_HELD: [u8; 32] = [0xA3; 32];

#[tokio::test]
async fn a_reference_to_content_the_receiver_holds_is_delivered_with_nothing_sent() {
    let f = connected_pair().await;
    f.router.held_content.lock().insert(HELD);

    let delivered = f.send_bulk_reference(2, HELD, 4096, TEST_TIMEOUT).await.expect("the receiver holds the content");
    assert_eq!((delivered.bytes_transferred, delivered.chunks), (4096, 0));

    let offered = f.router.bulk_references.lock();
    assert_eq!(offered.len(), 1);
    assert_eq!((offered[0].stream_id, offered[0].content_hash, offered[0].total_bytes), (2, HELD, 4096));
    assert!(f.router.bulk_chunks.lock().is_empty(), "no chunk of it is sent");
}

#[tokio::test]
async fn a_reference_to_content_the_receiver_does_not_hold_is_refused_and_the_content_sent_in_full() {
    let f = connected_pair().await;
    let content = payload(64 * 1024);

    let refused = f.send_bulk_reference(2, NOT_HELD, content.len() as u64, TEST_TIMEOUT).await;
    assert!(
        matches!(&refused, Err(BulkError::PeerRejected { reason_code: FailureCode::DedupCacheMiss, .. })),
        "refused with the application's reason: {refused:?}",
    );

    // The stream is free for the transfer in full.
    let delivered = f.send_bulk(2, &content, TEST_TIMEOUT).await.expect("sent in full");
    assert_eq!(delivered.bytes_transferred, content.len() as u64);
    transfers_completed(&f.router, 1).await;
}

#[tokio::test]
async fn the_listeners_reference_is_answered_by_the_diallers_application() {
    let f = connected_pair().await;
    f.set_content_holder(|content_hash, total_bytes| *content_hash == HELD && total_bytes == 512);
    let sender = f.bulk_sender();
    let clearance = f.agreed_clearance();

    let held = uuid::Uuid::now_v7();
    sender.refer(1, held, HELD, 512, clearance).await.expect("the offer is sent");
    eventually("the held content's offer acknowledged", || !f.router.bulk_acknowledgements.lock().is_empty()).await;
    {
        let acknowledged = f.router.bulk_acknowledgements.lock();
        assert_eq!(
            (acknowledged[0].stream_id, acknowledged[0].transfer_id, acknowledged[0].total_bytes, acknowledged[0].total_chunks),
            (1, held, 512, 0),
        );
    }

    // The same address at another size is other content.
    sender.refer(1, uuid::Uuid::now_v7(), HELD, 513, clearance).await.expect("the offer is sent");
    eventually("the other offer refused", || !f.router.bulk_refusals.lock().is_empty()).await;
    let refusals = f.router.bulk_refusals.lock();
    assert_eq!((refusals[0].stream_id, refusals[0].reason_code), (1, FailureCode::DedupCacheMiss));
    assert_eq!(f.router.bulk_acknowledgements.lock().len(), 1);
}

/// The listener offers by reference and awaits the answer, as the dialler
/// does: delivered with nothing sent where the dialler's application
/// holds the content, refused with its reason where it does not.
#[tokio::test]
async fn the_listener_awaits_the_answer_to_its_reference() {
    let f = connected_pair().await;
    f.set_content_holder(|content_hash, total_bytes| *content_hash == HELD && total_bytes == 512);
    let listener = f.listener();

    let delivered = listener.send_bulk_reference(1, HELD, 512, TEST_TIMEOUT).await.expect("the dialler's application holds the content");
    assert_eq!((delivered.bytes_transferred, delivered.chunks), (512, 0));

    let refused = listener.send_bulk_reference(1, NOT_HELD, 512, TEST_TIMEOUT).await;
    assert!(
        matches!(&refused, Err(BulkError::PeerRejected { reason_code: FailureCode::DedupCacheMiss, .. })),
        "refused with the application's reason: {refused:?}",
    );
    // Its router is told of both answers, as of every frame.
    assert_eq!((f.router.bulk_acknowledgements.lock().len(), f.router.bulk_refusals.lock().len()), (1, 1));
}

#[tokio::test]
async fn content_withdrawn_is_told_to_the_peers_application_each_way() {
    let f = connected_pair().await;
    f.router.held_content.lock().insert(HELD);

    f.revoke_content(HELD).await.expect("the dialler's connection is live");
    eventually("the listener's application is told", || !f.router.revoked_content.lock().is_empty()).await;
    assert_eq!(*f.router.revoked_content.lock(), [HELD]);
    // The recording application lets go of what was withdrawn: a
    // reference to it is refused from then on.
    let refused = f.send_bulk_reference(2, HELD, 4096, TEST_TIMEOUT).await;
    assert!(matches!(&refused, Err(BulkError::PeerRejected { .. })), "{refused:?}");

    let handle = f.conn_handle.lock().clone().expect("the listener holds the connection");
    handle.revoke_content(NOT_HELD).expect("the listener's connection is live");
    let told = tokio::time::timeout(TEST_TIMEOUT, f.recv()).await.expect("told in time").expect("the session is live");
    assert!(matches!(&told, Inbound::ContentRevoked { content_hash } if *content_hash == NOT_HELD), "{told:?}");
}
