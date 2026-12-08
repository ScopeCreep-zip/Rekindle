//! Datagram tests over real Unix sockets — request/reply, notify.
//! Proves the control plane works end-to-end through io_uring read/write
//! tasks, AEAD encryption, lane demux, handler dispatch, and router delivery.

use super::harness::*;

#[tokio::test]
async fn request_delivered_to_router_with_correct_payload() {
    let f = connected_pair().await;

    let payload = b"daemon:get_status";
    f.send_request(payload, TEST_TIMEOUT).await
        .expect("send_request must succeed");

    let requests = f.router.requests.lock();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].payload, payload.as_slice());
}

#[tokio::test]
async fn request_reply_returns_payload() {
    let f = connected_pair().await;

    let result = f.request_reply(b"echo-me", TEST_TIMEOUT).await
        .expect("request_reply must succeed");

    // The fixture's router echoes the request payload back
    assert_eq!(result.payload, b"echo-me".as_slice());
}

#[tokio::test]
async fn a_dialler_awaiting_an_answer_when_its_session_ends_is_told_then_and_not_at_its_time() {
    use rekindle_transport_ipc::v4::client::RequestReplyError;

    let f = connected_pair().await;
    // The listener's application takes the request and has not answered.
    *f.router.leave_requests_unanswered.lock() = true;

    let asking = f.request_reply(b"still there?", TEST_TIMEOUT * 6);
    let ending = async {
        eventually("the listener's application has the request", || !f.router.requests.lock().is_empty()).await;
        f.cancel.cancel();
    };
    let told = tokio::time::timeout(TEST_TIMEOUT, async { tokio::join!(asking, ending).0 }).await;

    let unanswered = told.expect("the asker is told when the session ends, long before its own time");
    // Told that the session ended, and how.
    assert!(matches!(unanswered, Err(RequestReplyError::SessionEnded(Some(_)))), "{unanswered:?}");
    // A call made after is told the same, and nothing is sent for it.
    let after = f.request_reply(b"anyone?", TEST_TIMEOUT).await;
    assert!(matches!(after, Err(RequestReplyError::SessionEnded(Some(_)))), "{after:?}");
}

/// A payload of `len` bytes no two of whose stretches are alike: a body
/// delivered short, shifted or from another message does not equal it.
fn patterned(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|at| at.to_le_bytes().iter().fold(seed, |sum, byte| sum.wrapping_mul(31).wrapping_add(*byte))).collect()
}

/// Beyond a Control frame (64 KiB) several times over, and well within a
/// message.
const BEYOND_A_FRAME: usize = 300 * 1024;

#[tokio::test]
async fn a_request_and_its_answer_each_beyond_a_frame_arrive_whole() {
    let f = connected_pair().await;
    let asked = patterned(BEYOND_A_FRAME, 1);

    // The listener's application answers a request with its own payload.
    let answer = f.request_reply(&asked, TEST_TIMEOUT).await.expect("a request beyond a frame is sent and answered");
    assert_eq!(answer.payload.len(), asked.len());
    assert!(answer.payload == asked.as_slice(), "the answer is the request's payload, whole");
    {
        let requests = f.router.requests.lock();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].payload == asked.as_slice(), "the application was given the request whole");
    }
    // Their bodies were the session's own transfers: no application was
    // told of a transfer.
    assert!(f.router.bulk_chunks.lock().is_empty());
    assert!(f.router.bulk_completes.lock().is_empty());
    assert!(f.router.bulk_acknowledgements.lock().is_empty());

    // The session carries a small message after as before.
    let small = f.request_reply(b"small", TEST_TIMEOUT).await.expect("the session goes on");
    assert_eq!(small.payload, &b"small"[..]);
}

#[tokio::test]
async fn the_listener_asks_and_the_dialler_answers_each_beyond_a_frame() {
    let mut f = connected_pair().await;
    let listener = f.listener();
    let client = f.take_client();
    let (question, reply) = (patterned(BEYOND_A_FRAME, 2), patterned(BEYOND_A_FRAME + 4096, 3));

    let asking = listener.request_reply(&question, LEVEL, TEST_TIMEOUT);
    let answering = async {
        let request = asked(&client).await;
        assert!(request.payload == question.as_slice(), "the dialler's application was given the request whole");
        request.answer.reply_when_room(7, &reply).await.expect("an answer beyond a frame is sent");
    };
    let (answer, ()) = tokio::join!(asking, answering);

    let answer = answer.expect("the dialler's application answered");
    assert!(answer.payload == reply.as_slice() && answer.status_phase == 7, "the answer arrives whole");
    client.shutdown().await;
}

#[tokio::test]
async fn a_notification_beyond_a_frame_arrives_whole() {
    let f = connected_pair().await;
    let told = patterned(BEYOND_A_FRAME, 4);

    f.send_notify(&told).await.expect("a notification beyond a frame is sent");
    eventually("the listener's application has the notification", || !f.router.notifications.lock().is_empty()).await;
    let notifications = f.router.notifications.lock();
    assert_eq!(notifications.len(), 1);
    assert!(notifications[0].payload == told.as_slice(), "whole");
}

#[tokio::test]
async fn an_answer_beyond_a_frame_given_without_waiting_is_refused_and_given_again_with() {
    use rekindle_transport_ipc::v4::router::NotAnswered;
    use rekindle_transport_ipc::v4::wire::outbound::SendFrameError;

    let mut f = connected_pair().await;
    let listener = f.listener();
    let client = f.take_client();
    let reply = patterned(BEYOND_A_FRAME, 5);

    let asking = listener.request_reply(b"all of it", LEVEL, TEST_TIMEOUT);
    let answering = async {
        let request = asked(&client).await;
        // The answer that never waits cannot send a body ahead of itself.
        let Err(NotAnswered { answer, why }) = request.answer.reply(0, &reply) else {
            panic!("an answer beyond a frame is not given without waiting")
        };
        assert!(matches!(why, SendFrameError::TooLarge { .. }), "{why:?}");
        answer.reply_when_room(0, &reply).await.expect("the answer given back is given again");
    };
    let (answer, ()) = tokio::join!(asking, answering);
    assert!(answer.expect("answered").payload == reply.as_slice(), "the answer given again arrives whole");
    client.shutdown().await;
}

#[tokio::test]
async fn an_applications_transfer_is_refused_on_a_stream_that_carries_message_bodies() {
    use rekindle_transport_ipc::v4::client::BulkError;
    use rekindle_transport_ipc::v4::wire::constants::FIRST_BODY_STREAM;

    let f = connected_pair().await;
    let listener = f.listener();
    for stream_id in [FIRST_BODY_STREAM, u8::MAX] {
        let refused = listener.send_bulk(stream_id, uuid::Uuid::now_v7(), bytes::Bytes::from_static(b"not a body"), TEST_TIMEOUT).await;
        assert!(matches!(refused, Err(BulkError::StreamReserved { stream_id: named }) if named == stream_id), "{refused:?}");
    }
    // The stream below them is an application's as any other.
    listener
        .send_bulk(FIRST_BODY_STREAM - 1, uuid::Uuid::now_v7(), bytes::Bytes::from_static(b"a transfer"), TEST_TIMEOUT)
        .await
        .expect("the last stream of the application's");
}

/// The next request the dialler's application is given, with its answer.
async fn asked(client: &rekindle_transport_ipc::v4::client::IpcClient) -> rekindle_transport_ipc::v4::router::Request {
    use rekindle_transport_ipc::v4::client::Inbound;
    let taken = tokio::time::timeout(TEST_TIMEOUT, async {
        loop {
            match client.recv().await {
                Some(Inbound::Request(request)) => break request,
                Some(_) => {}
                None => panic!("the session ended before the request arrived"),
            }
        }
    });
    taken.await.expect("the listener's request arrives within the deadline")
}

#[tokio::test]
async fn the_listener_asks_the_dialler_and_both_its_asker_and_its_router_have_the_answer() {
    let mut f = connected_pair().await;
    let listener = f.listener();
    let client = f.take_client();

    let asking = listener.request_reply(b"which profile?", LEVEL, TEST_TIMEOUT);
    let answering = async {
        let request = asked(&client).await;
        assert_eq!(&request.payload[..], b"which profile?");
        request.answer.reply_when_room(7, b"work").await.expect("the answer is sent");
    };
    let (answer, ()) = tokio::join!(asking, answering);

    let answer = answer.expect("the dialler's application answered");
    assert_eq!((&answer.payload[..], answer.status_phase), (&b"work"[..], 7));
    // The application's router is told of the answer as of every frame.
    {
        let replies = f.router.replies.lock();
        assert_eq!(replies.len(), 1);
        assert_eq!((&replies[0].payload[..], replies[0].status_phase), (&b"work"[..], 7));
    }
    client.shutdown().await;
}

#[tokio::test]
async fn a_request_the_diallers_application_rejects_fails_the_listeners_asker_with_its_reason() {
    use rekindle_transport_ipc::v4::client::RequestReplyError;
    use rekindle_transport_ipc::v4::wire::failure::FailureCode;

    let mut f = connected_pair().await;
    let listener = f.listener();
    let client = f.take_client();

    let asking = listener.request_reply(b"unlock", LEVEL, TEST_TIMEOUT);
    let rejecting = async {
        let request = asked(&client).await;
        request.answer.reject_when_room(FailureCode::RouteDenied, "not now").await.expect("the refusal is sent");
    };
    let (refused, ()) = tokio::join!(asking, rejecting);

    assert!(
        matches!(&refused, Err(RequestReplyError::Rejected { reason_code: FailureCode::RouteDenied, detail }) if detail == "not now"),
        "{refused:?}"
    );
    assert_eq!(f.router.rejects.lock().len(), 1, "the application's router is told of the refusal");
    client.shutdown().await;
}

#[tokio::test]
async fn a_listener_awaiting_an_answer_when_its_session_ends_is_told_then_and_not_at_its_time() {
    use rekindle_transport_ipc::v4::client::RequestReplyError;

    let mut f = connected_pair().await;
    let listener = f.listener();
    let client = f.take_client();

    let asking = listener.request_reply(b"still there?", LEVEL, TEST_TIMEOUT * 6);
    let leaving = async {
        // The dialler's application holds the answer when its session
        // ends, and after: the asker is told of the end, not of a request
        // let go.
        let request = asked(&client).await;
        drop(client);
        request
    };
    let told = tokio::time::timeout(TEST_TIMEOUT, async { tokio::join!(asking, leaving) }).await;

    let (unanswered, _held) = told.expect("the asker is told when the session ends, long before its own time");
    // Told that the session ended, and how; and the listener's
    // application is told the same of the session.
    assert!(matches!(unanswered, Err(RequestReplyError::SessionEnded(Some(_)))), "{unanswered:?}");
    eventually("the listener's application is told how the session ended", || !f.router.session_ends.lock().is_empty()).await;
}

/// An application that takes a request and lets go of its answer has the
/// requester told so at once: the asker does not wait out its time.
#[tokio::test]
async fn a_request_whose_answer_the_application_lets_go_of_fails_its_asker_at_once() {
    use rekindle_transport_ipc::v4::client::RequestReplyError;
    use rekindle_transport_ipc::v4::wire::failure::FailureCode;

    let f = connected_pair().await;
    *f.router.leave_requests_unanswered.lock() = true;

    let asking = f.request_reply(b"anyone?", TEST_TIMEOUT * 6);
    let letting_go = async {
        eventually("the listener's application holds the answer", || !f.router.unanswered.lock().is_empty()).await;
        drop(f.router.unanswered.lock().pop());
    };
    let told = tokio::time::timeout(TEST_TIMEOUT, async { tokio::join!(asking, letting_go).0 }).await;

    let unanswered = told.expect("the asker is told when the answer is let go of, long before its own time");
    assert!(
        matches!(&unanswered, Err(RequestReplyError::Rejected { reason_code: FailureCode::RequestUnanswered, .. })),
        "{unanswered:?}"
    );
    // The session goes on.
    *f.router.leave_requests_unanswered.lock() = false;
    f.request_reply(b"again", TEST_TIMEOUT).await.expect("answered once the application answers");
}

/// An application that takes a request and keeps its answer past the
/// time the requester stated has the requester told at that time by the
/// listener's session, and what the application answers after is not sent.
#[tokio::test]
async fn a_request_unanswered_at_its_reply_time_is_answered_for_by_the_session() {
    use rekindle_transport_ipc::v4::wire::failure::FailureCode;
    use rekindle_transport_ipc::v4::wire::outbound::OutboundFrame;

    let mut f = connected_pair().await;
    let listener = f.listener();
    let client = f.take_client();

    // The listener asks and awaits only the taking: its router hears what
    // becomes of the request. The dialler's application keeps the answer.
    let reply_time = std::time::Duration::from_millis(300);
    listener.send_request(b"slow", LEVEL, reply_time).await.expect("the dialler's application takes it");
    let request = asked(&client).await;

    eventually("the listener's application is told the request went unanswered", || !f.router.rejects.lock().is_empty()).await;
    assert_eq!(f.router.rejects.lock()[0].reason_code, FailureCode::ReplyTimeout);

    // Answered for: the application's own answer, late, is not sent, and
    // the next thing the listener's router hears of is not a reply.
    request.answer.reply_when_room(0, b"late").await.expect("queued by the application");
    let after = uuid::Uuid::now_v7();
    client.send_raw_outbound(OutboundFrame::notify(after, client.agreed_clearance(), b"after")).await.expect("queued");
    eventually("the notification after it", || f.router.notifications.lock().iter().any(|told| told.message_id == after)).await;
    assert!(f.router.replies.lock().is_empty(), "an answer past its request's reply time is not sent");
    assert_eq!(f.router.rejects.lock().len(), 1, "a request is answered once");
    client.shutdown().await;
}

/// An end answers only what it was asked: an answer naming a request its
/// peer never made is not sent.
#[tokio::test]
async fn an_answer_to_a_request_never_made_is_not_sent() {
    use rekindle_transport_ipc::v4::client::Inbound;
    use rekindle_transport_ipc::v4::wire::outbound::OutboundFrame;

    let f = connected_pair().await;
    let listener = f.listener();

    // The dialler has sent the listener no delivery: none is numbered one.
    let never_made = std::num::NonZeroU64::new(1).expect("one is not zero");
    listener.outbound_tx.send(OutboundFrame::reply(never_made, 0, b"unasked")).expect("queued by the application");
    let after = uuid::Uuid::now_v7();
    listener.outbound_tx.send(OutboundFrame::notify(after, f.agreed_clearance(), b"after")).expect("queued");

    let first = tokio::time::timeout(TEST_TIMEOUT, f.recv()).await.expect("the notification arrives").expect("the session is live");
    assert!(
        matches!(&first, Inbound::Notify { message_id, .. } if *message_id == after),
        "the dialler's application was given {first:?} before the notification"
    );
}

/// An asker that stopped waiting has no answer, and nobody else has it
/// for it: an answer that comes after is not queued for the application.
#[tokio::test]
async fn an_answer_that_comes_after_its_asker_gave_up_reaches_nobody() {
    use rekindle_transport_ipc::v4::client::{Inbound, RequestReplyError};
    use rekindle_transport_ipc::v4::wire::outbound::OutboundFrame;

    let f = connected_pair().await;
    // The listener's application takes the request and has not answered.
    *f.router.leave_requests_unanswered.lock() = true;

    // The asker stops waiting well inside the time it stated, so the
    // listener still owes the answer and sends it.
    let asking = f.request_reply(b"too slow", TEST_TIMEOUT);
    let gave_up: Result<Result<_, RequestReplyError>, _> = tokio::time::timeout(std::time::Duration::from_millis(200), asking).await;
    assert!(gave_up.is_err(), "the listener's application has not answered: {gave_up:?}");

    let answer = f.router.unanswered.lock().pop().expect("the listener's application holds the answer");
    let listener = f.listener();
    answer.reply(0, b"late").expect("queued by the application");
    let after = uuid::Uuid::now_v7();
    listener.outbound_tx.send(OutboundFrame::notify(after, f.agreed_clearance(), b"after")).expect("queued");

    let first = tokio::time::timeout(TEST_TIMEOUT, f.recv()).await.expect("the notification arrives").expect("the session is live");
    assert!(
        matches!(&first, Inbound::Notify { message_id, .. } if *message_id == after),
        "the dialler's application was given {first:?} before the notification"
    );
}

/// A call that awaits only that its request was taken has no use for the
/// answer, and the application is not left to match answers to requests:
/// the answer, and a later rejection of the same request, reach nobody.
#[tokio::test]
async fn an_answer_to_a_request_whose_caller_awaited_only_its_taking_reaches_nobody() {
    use rekindle_transport_ipc::v4::client::Inbound;
    use rekindle_transport_ipc::v4::wire::outbound::OutboundFrame;

    let f = connected_pair().await;
    // The listener's application answers every request it takes.
    f.send_request(b"taken", TEST_TIMEOUT).await.expect("the listener's application takes it");
    eventually("the listener's application has answered", || !f.router.requests.lock().is_empty()).await;

    let after = uuid::Uuid::now_v7();
    f.outbound_tx().send(OutboundFrame::notify(after, f.agreed_clearance(), b"after")).expect("queued");
    let first = tokio::time::timeout(TEST_TIMEOUT, f.recv()).await.expect("the notification arrives").expect("the session is live");
    assert!(
        matches!(&first, Inbound::Notify { message_id, .. } if *message_id == after),
        "the dialler's application was given {first:?} before the notification"
    );
}

/// A request and a notification are sent at a clearance their sender
/// chooses, at or below the session's, and the receiving application is
/// told it: what it carries them on at. One above the session's is not
/// sent, and its sender is told.
#[tokio::test]
async fn a_request_and_a_notification_carry_the_level_they_were_sent_at_and_none_above_the_sessions_is_sent() {
    use rekindle_transport_ipc::v4::client::{ClientError, RequestReplyError, SendError};
    use rekindle_transport_ipc::v4::wire::clearance::Clearance;

    let mut f = connected_pair().await;
    let listener = f.listener();
    let client = f.take_client();
    assert_eq!(client.agreed_clearance(), LEVEL);

    // Below the session's: carried as stated, each way.
    client.request_reply(b"at public", Clearance::Public, TEST_TIMEOUT).await.expect("answered");
    client.send_notify(b"told at public", Clearance::Public).await.expect("queued");
    eventually("the notification is delivered", || !f.router.notifications.lock().is_empty()).await;
    assert_eq!(f.router.requests.lock()[0].sender_clearance, Clearance::Public);
    assert_eq!(f.router.notifications.lock()[0].sender_clearance, Clearance::Public);

    let asking = listener.request_reply(b"from the listener", Clearance::Public, TEST_TIMEOUT);
    let answering = async {
        let request = asked(&client).await;
        assert_eq!(request.sender_clearance, Clearance::Public);
        request.answer.reply_when_room(0, b"").await.expect("the answer is sent");
    };
    tokio::join!(asking, answering).0.expect("the dialler's application answered");

    // Above the session's: refused before anything is sent, by every call.
    let above = Clearance::Confidential;
    let asked_above = client.request_reply(b"above", above, TEST_TIMEOUT).await;
    assert!(
        matches!(asked_above, Err(RequestReplyError::AboveClearance { level: Clearance::Confidential, session: LEVEL })),
        "{asked_above:?}"
    );
    let sent_above = client.send_request(b"above", above, TEST_TIMEOUT).await;
    assert!(matches!(sent_above, Err(SendError::AboveClearance { .. })), "{sent_above:?}");
    let told_above = client.send_notify(b"above", above).await;
    assert!(matches!(told_above, Err(ClientError::AboveClearance { .. })), "{told_above:?}");
    let from_listener = listener.request_reply(b"above", above, TEST_TIMEOUT).await;
    assert!(matches!(from_listener, Err(RequestReplyError::AboveClearance { .. })), "{from_listener:?}");

    // Nothing of them reached the listener's application, and the session
    // goes on.
    client.request_reply(b"after", LEVEL, TEST_TIMEOUT).await.expect("the session is unaffected");
    assert_eq!(f.router.requests.lock().len(), 2);
    assert_eq!(f.router.notifications.lock().len(), 1);
    client.shutdown().await;
}

#[tokio::test]
async fn notify_delivered_to_router() {
    let f = connected_pair().await;

    f.send_notify(b"vault-unlocked").await
        .expect("send_notify must succeed");

    // A notify is not awaited by its sender: it arrives when it arrives.
    eventually("the notify is delivered", || !f.router.notifications.lock().is_empty()).await;

    let notifications = f.router.notifications.lock();
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].payload, b"vault-unlocked".as_slice());
}

#[tokio::test]
async fn fifty_requests_all_delivered_in_order() {
    let f = connected_pair().await;

    for i in 0..50u8 {
        f.send_request(&[i; 32], TEST_TIMEOUT).await
            .unwrap_or_else(|e| panic!("request {i} failed: {e:?}"));
    }

    let requests = f.router.requests.lock();
    assert_eq!(requests.len(), 50);
    for (i, req) in (0u8..).zip(requests.iter()) {
        assert_eq!(req.payload, vec![i; 32], "request {i} payload mismatch");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sustained_request_reply_1000_multi_thread() {
    let f = connected_pair().await;

    for i in 0..1000u32 {
        let payload = i.to_le_bytes();
        f.send_request(&payload, TEST_TIMEOUT).await
            .unwrap_or_else(|e| panic!("request {i} failed: {e:?}"));
    }

    let requests = f.router.requests.lock();
    assert_eq!(requests.len(), 1000);
}
