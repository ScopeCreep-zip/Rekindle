//! Inbound transfer semantics over a real socket, at the public boundary.
//!
//! The fixture's server is the peer: it sends stream frames as the wire
//! carries them (`ConnectionHandle::outbound_tx`, the real encoder), in
//! whatever order and shape a test needs, including the shapes a faulty or
//! hostile sender produces. The client is the system under test, observed
//! only as an application observes it: what `recv_bulk` returns, what its
//! `send_bulk` returns, and what it answers the peer (STREAM_ACK and
//! STREAM_NACK, reaching the server's router as `on_bulk_acknowledged` and
//! `on_bulk_refused`).
//!
//! A transfer is stated once, by its STREAM_OPEN: its bytes, its chunk
//! size and its content hash. It has no end frame: it ends at the last
//! chunk that statement gives it.

use std::time::Duration;

use rekindle_transport_ipc::v4::client::BulkError;
use rekindle_transport_ipc::v4::codec::stream::ack;
use rekindle_transport_ipc::v4::stream::flow_control::Windows;
use rekindle_transport_ipc::v4::wire::failure::FailureCode;
use rekindle_transport_ipc::v4::wire::frame_kind::StreamKind;
use rekindle_transport_ipc::v4::wire::outbound::{OutboundFrame, Payload};

use super::harness::{
    connected_pair_with_config, eventually, received, IpcFixture, IpcFixtureConfig, Peer, Transfer, CHUNK, TEST_TIMEOUT,
};

/// A connected pair whose receive windows take a whole test transfer
/// unread: the peer here writes its frames by hand and waits for no
/// credit, and each test reads only once everything is sent.
async fn connected_pair() -> IpcFixture {
    let roomy = Windows { session_chunks: 32, stream_chunks: 16 };
    connected_pair_with_config(IpcFixtureConfig { receive_windows: Some(roomy), ..IpcFixtureConfig::for_test() }).await
}

/// The failure codes of the client's STREAM_NACKs the server has seen.
fn refusals(f: &IpcFixture) -> Vec<(u8, FailureCode)> {
    f.router.bulk_refusals.lock().iter().map(|refusal| (refusal.stream_id, refusal.reason_code)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reordered_and_repeated_chunks_complete_the_transfer_once() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(4, 0x10);

    peer.open(2, &transfer);
    // The transfer ends at chunk 1, the last of the four to arrive.
    for index in [2, 0, 0, 3, 2, 1] {
        peer.chunk(2, &transfer, index);
    }

    let (stream_id, content) = received(&f).await;
    assert_eq!(stream_id, 2);
    assert_eq!(content.expect("the transfer completes"), transfer.content());

    eventually("the sender is acknowledged", || !f.router.bulk_acknowledgements.lock().is_empty()).await;
    let acknowledged = f.router.bulk_acknowledgements.lock();
    assert_eq!(acknowledged.len(), 1, "one acknowledgement for one transfer");
    assert_eq!(
        (acknowledged[0].stream_id, acknowledged[0].transfer_id, acknowledged[0].total_bytes, acknowledged[0].total_chunks),
        (2, transfer.id, transfer.total_bytes(), transfer.chunk_count()),
    );
    assert!(refusals(&f).is_empty(), "a repeated chunk is not a fault of the transfer");
}

/// The last chunk is what remains of the bytes announced: shorter than
/// the others, and the transfer ends with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transfer_ends_with_a_last_chunk_of_the_bytes_that_remain() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer::of_lengths(0x20, &[CHUNK, CHUNK, 37]);

    peer.open(4, &transfer);
    peer.chunk(4, &transfer, 2);
    peer.chunk(4, &transfer, 0);
    peer.chunk(4, &transfer, 1);

    let (_, content) = received(&f).await;
    assert_eq!(content.expect("the transfer completes"), transfer.content());
    eventually("the sender is acknowledged", || !f.router.bulk_acknowledgements.lock().is_empty()).await;
    let acknowledged = f.router.bulk_acknowledgements.lock();
    assert_eq!((acknowledged[0].total_bytes, acknowledged[0].total_chunks), (237, 3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn content_that_does_not_prove_the_announced_hash_fails_and_the_sender_is_told() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(2, 0x30);

    peer.open_stating(1, &transfer, transfer.total_bytes(), [0xEE; 32]);
    peer.chunk(1, &transfer, 0);
    peer.chunk(1, &transfer, 1);

    let (stream_id, content) = received(&f).await;
    assert_eq!(stream_id, 1);
    assert!(matches!(content, Err(BulkError::TransferFailed { stream_id: 1, .. })), "got {content:?}");
    eventually("the sender is refused", || !refusals(&f).is_empty()).await;
    assert_eq!(refusals(&f), [(1, FailureCode::ContentHashMismatch)]);
    assert_eq!(f.router.bulk_refusals.lock()[0].transfer_id, Some(transfer.id), "the refusal names its transfer");
    assert!(f.router.bulk_acknowledgements.lock().is_empty(), "a failed transfer is never acknowledged");
}

/// A transfer is held to its OPEN from its first chunk: one at or beyond
/// the end the OPEN announced fails it as it arrives.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chunk_beyond_the_end_its_open_announced_fails_the_transfer() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(4, 0x40);
    let first_two = Transfer { id: transfer.id, chunks: transfer.chunks[..2].to_vec() };

    peer.open_stating(3, &transfer, first_two.total_bytes(), first_two.content_hash());
    peer.chunk(3, &transfer, 0);
    peer.chunk(3, &transfer, 3);

    let (_, content) = received(&f).await;
    assert!(matches!(content, Err(BulkError::TransferFailed { stream_id: 3, .. })), "got {content:?}");
    eventually("the sender is refused", || !refusals(&f).is_empty()).await;
    assert_eq!(refusals(&f), [(3, FailureCode::FrameMalformed)]);
    assert_eq!(f.router.bulk_refusals.lock()[0].transfer_id, Some(transfer.id), "the refusal names its transfer");
}

/// Every chunk has exactly the length its place gives it: the announced
/// chunk size, and for the last chunk what remains. A chunk of any other
/// length fails its transfer as it arrives, whichever way it is wrong.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chunk_of_another_length_than_its_place_has_fails_the_transfer() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    // On streams 1, 2 and 3: a chunk one byte short of the chunk size, a
    // chunk one byte over it, and a last chunk longer than what remains.
    let short = Transfer::of_lengths(0x44, &[CHUNK - 1, CHUNK]);
    let long = Transfer::of_lengths(0x48, &[CHUNK + 1, CHUNK]);
    let overrun = Transfer::of_lengths(0x4C, &[CHUNK, CHUNK]);

    peer.open_stating(1, &short, 2 * u64::from(CHUNK), short.content_hash());
    peer.chunk(1, &short, 0);
    peer.open_stating(2, &long, 2 * u64::from(CHUNK), long.content_hash());
    peer.chunk(2, &long, 0);
    peer.open_stating(3, &overrun, u64::from(CHUNK) + 50, overrun.content_hash());
    peer.chunk(3, &overrun, 0);
    peer.chunk(3, &overrun, 1);

    eventually("each sender is refused", || refusals(&f).len() == 3).await;
    assert_eq!(
        refusals(&f),
        [(1, FailureCode::FrameMalformed), (2, FailureCode::FrameMalformed), (3, FailureCode::FrameMalformed)],
    );
    let refused: Vec<(Option<uuid::Uuid>, u32)> =
        f.router.bulk_refusals.lock().iter().map(|refusal| (refusal.transfer_id, refusal.chunk_index)).collect();
    assert_eq!(refused, [(Some(short.id), 0), (Some(long.id), 0), (Some(overrun.id), 1)], "each names its transfer and chunk");
    for stream_id in 1..=3 {
        let (failed, content) = received(&f).await;
        assert_eq!(failed, stream_id);
        assert!(matches!(content, Err(BulkError::TransferFailed { .. })), "stream {stream_id}: {content:?}");
    }
    assert!(f.router.bulk_acknowledgements.lock().is_empty(), "a failed transfer is never acknowledged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_empty_transfer_completes_at_its_open() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer { id: uuid::Uuid::now_v7(), chunks: vec![] };

    peer.open(6, &transfer);

    let (stream_id, content) = received(&f).await;
    assert_eq!((stream_id, content.expect("the transfer completes")), (6, vec![]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chunks_of_a_cancelled_transfer_never_reach_the_next_one_on_its_stream() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let cancelled = Transfer::new(3, 0x50);
    let next = Transfer::new(3, 0x90);

    peer.open(7, &cancelled);
    peer.chunk(7, &cancelled, 0);
    peer.cancel(7, &cancelled);
    // Chunks the cancelled transfer had in flight, arriving after it ended
    // and before the next transfer opens on the stream.
    peer.chunk(7, &cancelled, 1);
    peer.chunk(7, &cancelled, 2);

    let (_, first) = received(&f).await;
    assert!(matches!(first, Err(BulkError::TransferFailed { stream_id: 7, .. })), "got {first:?}");

    peer.open(7, &next);
    peer.chunk(7, &next, 0);
    peer.chunk(7, &next, 2);
    peer.chunk(7, &next, 1);

    let (_, second) = received(&f).await;
    assert_eq!(second.expect("the next transfer completes"), next.content());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transfer_the_receiver_abandons_ends_and_its_sender_is_told() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(3, 0x60);

    peer.open(8, &transfer);
    peer.chunk(8, &transfer, 0);
    let first = tokio::time::timeout(TEST_TIMEOUT, f.recv_bulk_chunk())
        .await
        .expect("the first chunk arrives")
        .expect("the connection is open");
    assert_eq!((first.stream_id, first.payload()), (8, transfer.chunks[0].as_slice()));
    f.abandon_inbound(8).await.expect("the connection is open");

    let (_, content) = received(&f).await;
    assert!(matches!(content, Err(BulkError::TransferFailed { stream_id: 8, .. })), "got {content:?}");
    eventually("the sender is refused", || !refusals(&f).is_empty()).await;
    assert_eq!(refusals(&f), [(8, FailureCode::ReceiverAbandoned)]);

    // The stream is free for the sender's next transfer.
    let next = Transfer::new(2, 0x70);
    peer.open(8, &next);
    peer.chunk(8, &next, 0);
    peer.chunk(8, &next, 1);
    let (_, content) = received(&f).await;
    assert_eq!(content.expect("the next transfer completes"), next.content());
}

/// A refusal names its transfer: one of a transfer that has already ended,
/// arriving while the stream carries the next, neither stops that next
/// transfer nor is taken as its answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_refusal_of_an_ended_transfer_leaves_the_streams_next_transfer_alone() {
    // A window of one chunk: the client's second chunk waits for credit
    // the server's application, held in its delivery, does not give.
    let f = pair_with_a_window_of_one().await;
    let peer = Peer::of(&f);
    let held = f.router.hold_bulk_chunks();
    // Two chunks.
    let payload = vec![0x7E; 20 * 1024 * 1024];
    let ended = uuid::Uuid::now_v7();

    let refuse_late = async {
        eventually("the server receives the first chunk", || !f.router.bulk_chunks.lock().is_empty()).await;
        // The transfer is under way and cannot complete: a refusal naming
        // another transfer on its stream arrives now.
        peer.frame(OutboundFrame::stream_nack(5, Some(ended), 0, FailureCode::ReceiverAbandoned, "of an earlier transfer"));
        // An empty transfer behind the refusal on the same lane: the
        // client that has it has handled the refusal before it.
        let behind = Transfer::new(0, 0x00);
        peer.open(9, &behind);
        let (stream_id, content) = received(&f).await;
        assert_eq!((stream_id, content.expect("the empty transfer completes")), (9, vec![]));
        drop(held);
    };
    let (delivered, ()) = tokio::join!(f.send_bulk(5, &payload, Duration::from_secs(60)), refuse_late);

    let delivered = delivered.expect("the transfer under way is acknowledged, not refused");
    assert_eq!((delivered.bytes_transferred, delivered.chunks), (payload.len() as u64, 2));
}

/// A STREAM_ACK states its sender's inbound chain, which is the
/// transfer's sender's outbound chain: one that states a link the sender
/// does not hold at that position ends the session, for that reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_acknowledgement_stating_a_chain_the_sender_does_not_hold_ends_the_session() {
    use rekindle_transport_ipc::v4::audit::chain::Statement;
    use rekindle_transport_ipc::v4::io::read_task::SessionOutcome;

    let f = connected_pair().await;
    let peer = Peer::of(&f);

    // The client sends, so its outbound chain has links to state.
    f.send_request(b"chained", TEST_TIMEOUT).await.expect("the request is acknowledged");
    eventually("the listener has chained what the client sent", || f.listener_inbound_chain().next_seq > 0).await;
    let truly = f.listener_inbound_chain();
    let ack = ack::StreamAckPayload {
        transfer_id: uuid::Uuid::now_v7(),
        ack_byte_count: 0,
        ack_chunk_count: 0,
        audit: Statement { next_seq: truly.next_seq, link: [0xD1; 32] },
    };
    peer.send(2, StreamKind::Ack, 0, Payload::write(|buf| ack::encode(&ack, buf)));

    let outcome = tokio::time::timeout(TEST_TIMEOUT, f.closed()).await.expect("the session ends");
    assert!(
        matches!(outcome, SessionOutcome::HandlerFatal { code: FailureCode::AuditChainDivergence, .. }),
        "ended for the chains' difference: {outcome:?}",
    );
}

/// A pair with a window of one chunk for the session and for each
/// transfer, so every chunk after a transfer's first is sent on a grant.
async fn pair_with_a_window_of_one() -> IpcFixture {
    let one = Windows { session_chunks: 1, stream_chunks: 1 };
    connected_pair_with_config(IpcFixtureConfig { receive_windows: Some(one), ..IpcFixtureConfig::for_test() }).await
}

/// Every chunk beyond the receiver's window is sent only once the
/// application has let go of one before it: the transfer arrives whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transfer_larger_than_its_window_completes_as_the_application_reads() {
    let f = pair_with_a_window_of_one().await;
    let sender = f.bulk_sender();
    // Three chunks: a chunk carries at most 16 MiB.
    let content = bytes::Bytes::from(rekindle_transport_ipc::fixture::payload(40 * 1024 * 1024));

    let (sent, received) = tokio::join!(
        sender.send(4, uuid::Uuid::now_v7(), content.clone(), f.agreed_clearance()),
        tokio::time::timeout(Duration::from_secs(60), f.recv_bulk()),
    );
    assert_eq!(sent.expect("every chunk is dispatched"), 3);
    let (stream_id, received) = received.expect("the transfer arrives in time").expect("the session is live");
    assert_eq!(stream_id, 4);
    assert!(received.expect("the transfer completes") == content, "the content arrives whole");
}

/// Two transfers under way share a session window of one chunk. The
/// application reads whole transfers; each chunk is let go as it is taken,
/// whichever transfer it is of, so neither waits behind the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn transfers_sharing_a_session_window_both_complete() {
    let f = pair_with_a_window_of_one().await;
    let sender = f.bulk_sender();
    let clearance = f.agreed_clearance();
    // Two chunks each.
    let first = bytes::Bytes::from(vec![0x11; 20 * 1024 * 1024]);
    let second = bytes::Bytes::from(vec![0x22; 20 * 1024 * 1024]);

    let receive_both = async {
        let mut received = Vec::new();
        for _ in 0..2 {
            let (stream_id, content) = tokio::time::timeout(Duration::from_secs(60), f.recv_bulk())
                .await
                .expect("a transfer arrives in time")
                .expect("the session is live");
            received.push((stream_id, content.expect("the transfer completes")));
        }
        received.sort_unstable_by_key(|(stream_id, _)| *stream_id);
        received
    };
    let (sent_first, sent_second, received) = tokio::join!(
        sender.send(1, uuid::Uuid::now_v7(), first.clone(), clearance),
        sender.send(2, uuid::Uuid::now_v7(), second.clone(), clearance),
        receive_both,
    );
    assert_eq!((sent_first.expect("dispatched"), sent_second.expect("dispatched")), (2, 2));
    assert_eq!(received.len(), 2);
    assert!(received[0].0 == 1 && received[0].1 == first, "stream 1's content");
    assert!(received[1].0 == 2 && received[1].1 == second, "stream 2's content");
}

/// The sender's deadline covers the dispatch: a transfer whose receiver's
/// application lets go of nothing has no credit for its second chunk, and
/// at the deadline the sender gives up, cancels it and tells the
/// receiver. The stream carries the next transfer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transfer_its_receiver_does_not_take_is_cancelled_at_its_senders_deadline() {
    let f = pair_with_a_window_of_one().await;
    let held = f.router.hold_bulk_chunks();
    // Two chunks.
    let payload = vec![0x3C; 20 * 1024 * 1024];

    let result = f.send_bulk(6, &payload, Duration::from_secs(2)).await;
    assert!(matches!(result, Err(BulkError::DispatchTimeout)), "the deadline covers the wait for credit: {result:?}");

    // The application returns from the delivery it was held in, and is
    // told after it that the transfer ended.
    drop(held);
    eventually("the server's application is told its transfer ended", || !f.router.bulk_failures.lock().is_empty()).await;
    assert!(f.router.bulk_completes.lock().is_empty(), "a cancelled transfer does not complete");

    let next = vec![0x4D; 64 * 1024];
    let delivered = f.send_bulk(6, &next, TEST_TIMEOUT).await.expect("the next transfer is acknowledged");
    assert_eq!(delivered.bytes_transferred, next.len() as u64);
}

/// A sender that sends more of a transfer than it was granted has the
/// transfer refused; the session carries on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chunks_beyond_a_transfers_credit_fail_the_transfer() {
    // The default pair: a transfer starts with a window of two chunks.
    let f = super::harness::connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(4, 0xA0);

    peer.open(3, &transfer);
    for index in 0..3 {
        peer.chunk(3, &transfer, index);
    }

    // Nothing is read until the sender is refused: a chunk the application
    // let go of would be credit for the third.
    eventually("the sender is refused", || !refusals(&f).is_empty()).await;
    assert_eq!(refusals(&f), [(3, FailureCode::BackpressureExhausted)]);
    let (stream_id, content) = received(&f).await;
    assert_eq!(stream_id, 3);
    assert!(matches!(content, Err(BulkError::TransferFailed { stream_id: 3, .. })), "got {content:?}");
    f.send_request(b"alive", TEST_TIMEOUT).await.expect("the session carries on");
}

/// A sender that sends more chunks than the session was granted ends the
/// session, for that reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chunks_beyond_the_sessions_credit_end_the_session() {
    use rekindle_transport_ipc::v4::io::read_task::SessionOutcome;

    // The default pair: a session window of four chunks, two a transfer.
    let f = super::harness::connected_pair().await;
    let peer = Peer::of(&f);
    let transfers = [Transfer::new(2, 0xB0), Transfer::new(2, 0xC0), Transfer::new(2, 0xD0)];

    // Nothing is read: the fifth chunk has no credit.
    for (stream_id, transfer) in (10u8..).zip(&transfers) {
        peer.open(stream_id, transfer);
        peer.chunk(stream_id, transfer, 0);
        peer.chunk(stream_id, transfer, 1);
    }

    let outcome = tokio::time::timeout(TEST_TIMEOUT, f.closed()).await.expect("the session ends");
    assert!(
        matches!(outcome, SessionOutcome::HandlerFatal { code: FailureCode::BudgetExhausted, .. }),
        "ended for the overrun: {outcome:?}",
    );
}

/// A receiver that does not let go of the chunks it was delivered holds
/// its sender back, and the transfer is still its to abandon: the sender
/// stops and hears why, and the stream carries the next transfer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sender_whose_transfer_is_abandoned_stops_and_hears_why() {
    use rekindle_transport_ipc::v4::bulk::{BulkConfig, BulkResources};

    // Two receive buffers, so a window of one chunk for the session and
    // for each transfer: the application holds the first chunk inside its
    // delivery, nothing is released, and the sender has credit for no
    // other of the six. The transfer cannot complete until the
    // application lets go, however fast the machine.
    let bulk = BulkResources::new(&BulkConfig { workers: 2, recv_buffers: 2, ..BulkConfig::default() })
        .expect("the default policies divide two workers and two buffers");
    let f = connected_pair_with_config(IpcFixtureConfig { bulk: Some(bulk), ..IpcFixtureConfig::for_test() }).await;
    let handle = f.conn_handle.lock().clone().expect("the server holds the connection");
    let held = f.router.hold_bulk_chunks();
    let payload = vec![0xA5; 96 * 1024 * 1024];

    let abandon = async {
        eventually("the server receives the first chunk", || !f.router.bulk_chunks.lock().is_empty()).await;
        handle.abandon_inbound(9).await.expect("the connection is open");
    };
    let (result, ()) = tokio::join!(f.send_bulk(9, &payload, Duration::from_secs(60)), abandon);
    // The application returns from its deliveries: the chunks still in
    // flight are read, and belong to no transfer.
    drop(held);

    match result {
        Err(BulkError::PeerRejected { reason_code: FailureCode::ReceiverAbandoned, .. }) => {}
        other => panic!("the sender hears the abandonment, got {other:?}"),
    }
    // The application is told of the end after the chunks it was given,
    // so after it has returned from the delivery the gate held it in.
    eventually("the server's application is told its transfer ended", || !f.router.bulk_failures.lock().is_empty()).await;
    assert_eq!(f.router.bulk_failures.lock().len(), 1, "told once");
    assert!(f.router.bulk_completes.lock().is_empty());

    // The connection carries the next transfer on the stream.
    let next = vec![0x5A; 64 * 1024];
    let delivered = f.send_bulk(9, &next, TEST_TIMEOUT).await.expect("the next transfer is acknowledged");
    assert_eq!(delivered.bytes_transferred, next.len() as u64);
}
