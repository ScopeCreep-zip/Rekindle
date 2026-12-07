//! A datagram the receiving end does not take is refused to its sender, by
//! name and with the reason, over a real socket: the application's own
//! refusal, a full application queue, and the bound on requests taken and
//! not yet answered. Observed only at the two applications' boundaries.

use rekindle_transport_ipc::v4::client::{Inbound, RequestReplyError, SendError};
use rekindle_transport_ipc::v4::wire::clearance::Clearance;
use rekindle_transport_ipc::v4::wire::failure::FailureCode;
use rekindle_transport_ipc::v4::wire::outbound::OutboundFrame;

use super::harness::*;

/// How many deliveries the client's application queue holds.
fn client_queue() -> u128 {
    rekindle_transport_ipc::v4::config::Queues::default().inbound as u128
}

/// A request the listener's application sends the client, waited on for a
/// minute.
fn request_from_listener(f: &IpcFixture, id: u128) {
    let request =
        OutboundFrame::request(uuid::Uuid::from_u128(id), std::time::Duration::from_secs(60), Clearance::Internal, &id.to_le_bytes());
    f.outbound_tx().send(request).expect("the listener's connection is live");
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
    let queue = client_queue();
    for id in 1..=queue {
        request_from_listener(&f, id);
    }
    eventually("the queue's last request acknowledged", || acknowledged(&f.router, queue)).await;

    let over = queue + 1;
    request_from_listener(&f, over);
    eventually("the refusal", || refusal_of(&f.router, over).is_some()).await;
    assert_eq!(refusal_of(&f.router, over), Some(FailureCode::BackpressureExhausted));
    assert!(!acknowledged(&f.router, over), "a refused request is not acknowledged");

    // The application reads one delivery, in order, and the next request
    // is taken.
    let first = f.recv().await.expect("the session is live");
    assert!(
        matches!(&first, Inbound::Request(request) if request.message_id == uuid::Uuid::from_u128(1)),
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
    let first = f.asked().await;
    assert_eq!(first.message_id, uuid::Uuid::from_u128(1));
    first.answer.reply_when_room(3, b"answer").await.expect("the client's connection is live");
    eventually("the reply", || !f.router.replies.lock().is_empty()).await;
    {
        let replies = f.router.replies.lock();
        assert_eq!((replies[0].correlation_id, replies[0].status_phase, &replies[0].payload[..]), (uuid::Uuid::from_u128(1), 3, &b"answer"[..]));
    }

    let next = over + 1;
    request_from_listener(&f, next);
    eventually("the next request acknowledged", || acknowledged(&f.router, next)).await;

    // It will not answer the second: that frees its place as an answer
    // does, and the requester is told why at once.
    let second = f.asked().await;
    assert_eq!(second.message_id, uuid::Uuid::from_u128(2));
    second.answer.reject_when_room(FailureCode::Application(7), "not served here").await.expect("the client's connection is live");
    eventually("the rejection", || refusal_of(&f.router, 2).is_some()).await;
    assert_eq!(refusal_of(&f.router, 2), Some(FailureCode::Application(7)));
    let after = next + 1;
    request_from_listener(&f, after);
    eventually("the request after the rejection acknowledged", || acknowledged(&f.router, after)).await;
}

/// A request its taker will not answer is rejected by name: the caller
/// waiting on the reply hears the application's reason at once.
#[tokio::test]
async fn a_request_taken_and_then_rejected_fails_its_caller_with_the_applications_reason() {
    let f = connected_pair().await;
    *f.router.reject_requests.lock() = Some(FailureCode::Application(9));

    let replied = f.request_reply(b"ask", TEST_TIMEOUT).await;
    assert!(
        matches!(&replied, Err(RequestReplyError::Rejected { reason_code: FailureCode::Application(9), detail }) if detail == "not answered"),
        "{replied:?}"
    );
    assert_eq!(f.router.requests.lock().len(), 1, "the request was taken: its refusal is the application's, after delivery");

    // The session goes on, and answers again once the application does.
    *f.router.reject_requests.lock() = None;
    let reply = f.request_reply(b"again", TEST_TIMEOUT).await.expect("answered once the application answers");
    assert_eq!(reply.payload, &b"again"[..]);

    // A request is answered once, and its answer is spent by answering:
    // an application can make a second only as a frame of its own, by the
    // request's number. Every delivery the dialler has sent is a request
    // the listener's application recorded, so the last of them, answered
    // above, has their count for its number. A rejection of it is not
    // sent, and what the listener sends after it is the next thing the
    // dialler's application has.
    let sent = u64::try_from(f.router.requests.lock().len()).expect("a count of requests fits a delivery's number");
    let answered = std::num::NonZeroU64::new(sent).expect("the dialler has sent requests");
    f.outbound_tx().send(OutboundFrame::reject(answered, FailureCode::Application(10), "late")).expect("the listener's connection is live");
    let after = uuid::Uuid::now_v7();
    f.outbound_tx().send(OutboundFrame::notify(after, Clearance::Internal, b"after")).expect("the listener's connection is live");
    let next = tokio::time::timeout(TEST_TIMEOUT, f.recv()).await.expect("delivered within the deadline").expect("the session is live");
    assert!(matches!(&next, Inbound::Notify { message_id, .. } if *message_id == after), "{next:?}");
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
