//! A datagram the receiving end does not take is refused to its sender, by
//! name and with the reason, over a real socket: the application's own
//! refusal, a full application queue, and the bound on requests taken and
//! not yet answered. Observed only at the two applications' boundaries.

use rekindle_transport_ipc::v4::client::{Inbound, RequestReplyError, SendError};
use rekindle_transport_ipc::v4::codec::datagram::{reply, request};
use rekindle_transport_ipc::v4::wire::clearance::Clearance;
use rekindle_transport_ipc::v4::wire::failure::FailureCode;
use rekindle_transport_ipc::v4::wire::frame_kind::DatagramKind;
use rekindle_transport_ipc::v4::wire::outbound::{OutboundFrame, Payload};

use super::harness::*;

/// The client's application queue holds this many deliveries.
const CLIENT_QUEUE: u128 = 256;

/// A request the listener's application sends the client, waited on for a
/// minute.
fn request_from_listener(f: &IpcFixture, id: u128) {
    let id_bytes = id.to_le_bytes();
    let request = request::DatagramRequestPayload {
        message_id: uuid::Uuid::from_u128(id),
        reply_timeout_ms: 60_000,
        sender_clearance: Clearance::Internal,
        application_payload: &id_bytes,
        conditions: &[],
    };
    let payload = Payload::try_write(|buf| request::encode(&request, buf)).expect("a small request encodes");
    f.outbound_tx()
        .send(OutboundFrame::Datagram { kind: DatagramKind::Request, payload })
        .expect("the listener's connection is live");
}

fn acknowledged(router: &MockRouter, id: u128) -> bool {
    router.acks.lock().iter().any(|ack| ack.message_ids.contains(&uuid::Uuid::from_u128(id)))
}

fn refusal_of(router: &MockRouter, id: u128) -> Option<FailureCode> {
    router
        .rejects
        .lock()
        .iter()
        .find(|reject| reject.rejected_message_id == uuid::Uuid::from_u128(id))
        .map(|reject| reject.reason_code)
}

#[tokio::test]
async fn a_request_the_application_refuses_fails_its_sender_with_the_reason() {
    let f = connected_pair().await;
    *f.router.refuse_deliveries.lock() = Some(FailureCode::RouteDenied);

    let replied = f.request_reply(b"ask", TEST_TIMEOUT).await;
    assert!(
        matches!(&replied, Err(RequestReplyError::Rejected { reason_code: FailureCode::RouteDenied, .. })),
        "{replied:?}"
    );
    let sent = f.send_request(b"ask", TEST_TIMEOUT).await;
    assert!(matches!(&sent, Err(SendError::Rejected { reason_code: FailureCode::RouteDenied, .. })), "{sent:?}");
    assert!(f.router.requests.lock().is_empty(), "a refused request is not delivered");

    // The refusals left the session usable.
    *f.router.refuse_deliveries.lock() = None;
    let reply = f.request_reply(b"again", TEST_TIMEOUT).await.expect("taken once the application takes requests");
    assert_eq!(reply.payload, &b"again"[..]);
}

#[tokio::test]
async fn a_request_beyond_the_applications_queue_is_refused_until_it_reads() {
    let f = connected_pair().await;
    for id in 1..=CLIENT_QUEUE {
        request_from_listener(&f, id);
    }
    eventually("the queue's last request acknowledged", || acknowledged(&f.router, CLIENT_QUEUE)).await;

    let over = CLIENT_QUEUE + 1;
    request_from_listener(&f, over);
    eventually("the refusal", || refusal_of(&f.router, over).is_some()).await;
    assert_eq!(refusal_of(&f.router, over), Some(FailureCode::BackpressureExhausted));
    assert!(!acknowledged(&f.router, over), "a refused request is not acknowledged");

    // The application reads one delivery, in order, and the next request
    // is taken.
    let first = f.recv().await.expect("the session is live");
    assert!(
        matches!(&first, Inbound::Request { message_id, .. } if *message_id == uuid::Uuid::from_u128(1)),
        "{first:?}"
    );
    let next = over + 1;
    request_from_listener(&f, next);
    eventually("the next request acknowledged", || acknowledged(&f.router, next)).await;
    assert_eq!(refusal_of(&f.router, next), None);
}

#[tokio::test]
async fn requests_taken_and_unanswered_are_bounded_and_an_answer_frees_a_place() {
    const BOUND: u128 = 4;
    let mut config = IpcFixtureConfig::for_test();
    config.max_pending_requests = Some(4);
    let f = connected_pair_with_config(config).await;

    for id in 1..=BOUND {
        request_from_listener(&f, id);
    }
    eventually("the bound's last request acknowledged", || acknowledged(&f.router, BOUND)).await;

    let over = BOUND + 1;
    request_from_listener(&f, over);
    eventually("the refusal", || refusal_of(&f.router, over).is_some()).await;
    assert_eq!(refusal_of(&f.router, over), Some(FailureCode::PendingRequestsExhausted));

    // The client's application answers the first request.
    let answer = reply::DatagramReplyPayload {
        message_id: uuid::Uuid::from_u128(1000),
        correlation_id: uuid::Uuid::from_u128(1),
        status_phase: 3,
        application_payload: b"answer",
        status_reason: "",
        status_message: "",
        conditions: &[],
    };
    let payload = Payload::try_write(|buf| reply::encode(&answer, buf)).expect("a small reply encodes");
    f.send_raw_outbound(OutboundFrame::Datagram { kind: DatagramKind::Reply, payload })
        .await
        .expect("the client's connection is live");
    eventually("the reply", || !f.router.replies.lock().is_empty()).await;

    let next = over + 1;
    request_from_listener(&f, next);
    eventually("the next request acknowledged", || acknowledged(&f.router, next)).await;
}

#[tokio::test]
async fn answered_requests_never_exhaust_the_bound() {
    let mut config = IpcFixtureConfig::for_test();
    config.max_pending_requests = Some(4);
    let f = connected_pair_with_config(config).await;
    for i in 0..64u8 {
        let reply = f.request_reply(&[i], TEST_TIMEOUT).await.unwrap_or_else(|error| panic!("request {i}: {error}"));
        assert_eq!(reply.payload, &[i][..]);
    }
}
