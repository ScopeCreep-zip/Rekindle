//! Interrupted transfers continued, over a real socket, at the public
//! boundary.
//!
//! A transfer is interrupted as an application interrupts one (a send
//! given up at its deadline, a connection dropped) or as a peer does (a
//! STREAM_CANCEL written by hand, `harness::Peer`), and continued as an
//! application continues one (`resume_bulk`, `BulkSender::resume`) or as a
//! peer does (a STREAM_RESUME written by hand). What is observed is what
//! the two applications see: what the sends return, what `recv_bulk` and
//! the router are given, and what the receiver states it holds.

use std::time::Duration;

use rekindle_transport_ipc::fixture::HeldDeliveries;
use rekindle_transport_ipc::v4::bulk::send::BulkSendError;
use rekindle_transport_ipc::v4::client::{BulkError, Inbound};
use rekindle_transport_ipc::v4::stream::flow_control::Windows;
use rekindle_transport_ipc::v4::stream::resume::{Held, ResumeConfig};
use rekindle_transport_ipc::v4::wire::failure::FailureCode;

use super::harness::{
    connected_pair_with_config, eventually, received, transfers_completed, IpcFixture, IpcFixtureConfig, Peer, Transfer, CHUNK,
    TEST_TIMEOUT,
};

/// How long these tests' sessions keep a suspended transfer: far longer
/// than a test lasts.
const KEPT_FOR: Duration = Duration::from_secs(600);
const KEPT_FOR_MS: u32 = 600_000;

/// Windows that take a whole hand-written transfer unread.
const ROOMY: Windows = Windows { session_chunks: 32, stream_chunks: 16 };

/// A window of one chunk: every chunk after a transfer's first waits for
/// the receiving application to let go of the one before.
const ONE: Windows = Windows { session_chunks: 1, stream_chunks: 1 };

/// Two chunks of a real transfer: a chunk carries at most 16 MiB.
const TWO_CHUNKS: usize = 20 * 1024 * 1024;

/// A pair that keeps interrupted transfers for `kept_for`, under `windows`.
async fn resumable_pair(windows: Windows, kept_for: Duration) -> IpcFixture {
    connected_pair_with_config(IpcFixtureConfig {
        receive_windows: Some(windows),
        resume: Some(ResumeConfig { kept_for, most: 16 }),
        ..IpcFixtureConfig::for_test()
    })
    .await
}

/// A pair whose server's application is held inside its delivery of the
/// first chunk it is given, under a window of one chunk: a transfer of
/// more than one chunk sent to it cannot go on until it is let out.
async fn pair_holding_the_first_chunk() -> (IpcFixture, HeldDeliveries) {
    let f = resumable_pair(ONE, KEPT_FOR).await;
    let held = f.router.hold_bulk_chunks();
    (f, held)
}

/// Let the server's application out of the delivery it is held in, and
/// wait until it has been told its transfer is suspended.
async fn released_and_suspended(f: &IpcFixture, held: HeldDeliveries) {
    drop(held);
    eventually("the server's application is told the transfer is suspended", || !f.router.bulk_suspensions.lock().is_empty()).await;
}

/// One chunk of a hand-written transfer held, and kept.
const ONE_CHUNK_KEPT: Held = Held { chunks: 1, bytes: 100, kept_for_ms: KEPT_FOR_MS };

/// Open `transfer` on `stream_id` as a peer, send its first chunk, stop
/// it, and wait until the client has stated what it holds of it.
async fn interrupted_after_its_first_chunk(f: &IpcFixture, peer: &Peer, stream_id: u8, transfer: &Transfer) {
    let before = stated(f).len();
    peer.open(stream_id, transfer);
    peer.chunk(stream_id, transfer, 0);
    peer.cancel(stream_id, transfer);
    eventually("the receiver states what it holds of the stopped transfer", || stated(f).len() > before).await;
}

/// What the client has stated it holds of the server's transfers, in the
/// order the server's application was told.
fn stated(f: &IpcFixture) -> Vec<(u8, uuid::Uuid, Held)> {
    f.router.bulk_held.lock().iter().map(|held| (held.stream_id, held.transfer_id, held.held)).collect()
}

/// The chunks the server's application was given, in order: each one's
/// transfer and index.
fn given(f: &IpcFixture) -> Vec<(uuid::Uuid, u32)> {
    f.router.bulk_chunks.lock().iter().map(|chunk| (chunk.transfer_id, chunk.chunk_index)).collect()
}

/// The length of `payload` as a transfer states it.
fn bytes_of(payload: &[u8]) -> u64 {
    u64::try_from(payload.len()).expect("a test payload's length")
}

/// A transfer its sender stops is kept, the sender is told what is held
/// of it, and it is continued from there on another stream: the receiving
/// application has the whole of it once, from the chunks it was given
/// before and after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_transfer_is_continued_from_what_its_receiver_holds() {
    assert_eq!(ONE_CHUNK_KEPT.bytes, u64::from(CHUNK));
    let f = resumable_pair(ROOMY, KEPT_FOR).await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(3, 0x10);

    interrupted_after_its_first_chunk(&f, &peer, 7, &transfer).await;
    assert_eq!(stated(&f), [(7, transfer.id, ONE_CHUNK_KEPT)]);

    // Continued on another stream, restating what its OPEN announced.
    peer.resume(8, &transfer);
    eventually("the receiver states where the transfer continues", || stated(&f).len() == 2).await;
    assert_eq!(stated(&f)[1], (8, transfer.id, ONE_CHUNK_KEPT));
    peer.chunk(8, &transfer, 2);
    peer.chunk(8, &transfer, 1);

    let (stream_id, content) = received(&f).await;
    assert_eq!(stream_id, 8, "it ends on the stream it was continued on");
    assert_eq!(content.expect("the transfer completes"), transfer.content());
    eventually("the sender is acknowledged", || !f.router.bulk_acknowledgements.lock().is_empty()).await;
    let acknowledged = f.router.bulk_acknowledgements.lock();
    assert_eq!((acknowledged[0].transfer_id, acknowledged[0].total_chunks), (transfer.id, 3), "the whole transfer, proved whole");
    assert!(f.router.bulk_refusals.lock().is_empty());
}

/// A resume is refused with its reason, and the sender waiting on it is
/// told: of a transfer nothing is kept of, and of one kept under another
/// announcement, which stays kept for the resume that states it truly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_the_receiver_does_not_take_is_refused_with_its_reason() {
    let f = resumable_pair(ROOMY, KEPT_FOR).await;
    let peer = Peer::of(&f);
    let sender = f.bulk_sender();
    let content = bytes::Bytes::from(vec![0x21; 64 * 1024]);

    let unknown = sender.resume(3, uuid::Uuid::now_v7(), content.clone()).await;
    assert!(matches!(unknown, Err(BulkSendError::ResumeRefused(FailureCode::TransferIdUnknown))), "{unknown:?}");

    let transfer = Transfer::new(2, 0x30);
    interrupted_after_its_first_chunk(&f, &peer, 4, &transfer).await;
    // Other content under the transfer's id: another announcement.
    let other = sender.resume(4, transfer.id, content).await;
    assert!(matches!(other, Err(BulkSendError::ResumeRefused(FailureCode::ContentAnchorMismatch))), "{other:?}");

    // The refusal cost the transfer nothing: it is continued and completes.
    peer.resume(4, &transfer);
    peer.chunk(4, &transfer, 1);
    let (_, whole) = received(&f).await;
    assert_eq!(whole.expect("the transfer completes"), transfer.content());
}

/// A sender ends a suspended transfer for good: it is kept no longer, its
/// receiving application is told its end once, and it cannot be continued.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_suspended_transfer_its_sender_resets_ends_and_is_kept_no_longer() {
    let f = resumable_pair(ROOMY, KEPT_FOR).await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(3, 0x40);

    interrupted_after_its_first_chunk(&f, &peer, 5, &transfer).await;
    peer.reset(5, &transfer, FailureCode::Application(3));

    let (stream_id, ended) = received(&f).await;
    assert_eq!(stream_id, 5);
    assert!(matches!(ended, Err(BulkError::TransferFailed { reason: "reset by the sender", .. })), "{ended:?}");

    let again = f.bulk_sender().resume(5, transfer.id, bytes::Bytes::from(transfer.content())).await;
    assert!(matches!(again, Err(BulkSendError::ResumeRefused(FailureCode::TransferIdUnknown))), "{again:?}");
}

/// A suspended transfer nobody continues ends when its time passes, and
/// its receiving application is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_suspended_transfer_nobody_continues_ends_at_its_time() {
    let f = resumable_pair(ROOMY, Duration::from_millis(1)).await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(3, 0x50);

    interrupted_after_its_first_chunk(&f, &peer, 6, &transfer).await;

    let (stream_id, ended) = received(&f).await;
    assert_eq!(stream_id, 6);
    assert!(matches!(ended, Err(BulkError::TransferFailed { reason: "not continued within its time", .. })), "{ended:?}");
}

/// A receiving application that will not keep what it was given of a
/// suspended transfer says so: the transfer ends for it, and its sender's
/// resume is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_suspended_transfer_its_receiver_forgets_cannot_be_continued() {
    let f = resumable_pair(ROOMY, KEPT_FOR).await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(3, 0x60);

    interrupted_after_its_first_chunk(&f, &peer, 2, &transfer).await;
    f.forget_suspended(transfer.id).await.expect("the connection is open");

    let (_, ended) = received(&f).await;
    assert!(matches!(ended, Err(BulkError::TransferFailed { reason: "forgotten by the receiver", .. })), "{ended:?}");
    let again = f.bulk_sender().resume(2, transfer.id, bytes::Bytes::from(transfer.content())).await;
    assert!(matches!(again, Err(BulkSendError::ResumeRefused(FailureCode::TransferIdUnknown))), "{again:?}");
}

/// A send given up at its deadline leaves its transfer suspended at the
/// receiver, which says what it holds; the sender continues it, and only
/// what the receiver did not hold is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_given_up_at_its_deadline_is_continued_and_sends_only_the_rest() {
    let (f, held) = pair_holding_the_first_chunk().await;
    let payload = vec![0x3C; TWO_CHUNKS];
    let transfer = uuid::Uuid::now_v7();

    let given_up = f.send_bulk_as(6, transfer, &payload, Duration::from_secs(2)).await;
    assert!(matches!(given_up, Err(BulkError::DispatchTimeout)), "{given_up:?}");

    // The receiver's statement of the stopped transfer reaches the
    // sending application.
    let told = tokio::time::timeout(TEST_TIMEOUT, f.recv()).await.expect("the receiver answers the cancel").expect("the session is live");
    let Inbound::TransferHeld { stream_id: 6, transfer_id, held: stated_held } = told else {
        panic!("the receiver's statement, got {told:?}")
    };
    assert_eq!((transfer_id, stated_held.chunks, stated_held.kept_for_ms), (transfer, 1, KEPT_FOR_MS));

    released_and_suspended(&f, held).await;

    let delivered = f.resume_bulk(6, transfer, &payload, TEST_TIMEOUT).await.expect("the continued transfer is acknowledged");
    assert_eq!((delivered.bytes_transferred, delivered.chunks), (bytes_of(&payload), 2), "the acknowledgement is of the whole");
    transfers_completed(&f.router, 1).await;
    assert_eq!(given(&f), [(transfer, 0), (transfer, 1)], "each chunk given once, the first before the interruption");
    assert!(f.router.bulk_failures.lock().is_empty(), "a suspended transfer has not failed");
    assert!(f.router.bulk_resumes.lock().is_empty(), "continued in the session that suspended it, nobody is asked");
}

/// Send `payload` as `transfer` on stream 9 of the fixture's own client
/// until the server has been given its first chunk, then drop the
/// connection under it; with the server's application let out of that
/// delivery and told the transfer is suspended.
async fn cut_off_after_its_first_chunk(f: &mut IpcFixture, held: HeldDeliveries, transfer: uuid::Uuid, payload: &bytes::Bytes) {
    let first = f.take_client();
    {
        let sending = first.send_bulk(9, transfer, payload.clone(), Duration::from_secs(60));
        tokio::pin!(sending);
        tokio::select! {
            ended = &mut sending => panic!("the transfer cannot end before its second chunk has credit: {ended:?}"),
            () = eventually("the server receives the first chunk", || !f.router.bulk_chunks.lock().is_empty()) => {}
        }
    }
    drop(first);
    released_and_suspended(f, held).await;
}

/// A transfer whose connection is lost under it is kept by the receiver
/// and continued on the sender's next connection: the receiving
/// application, which alone holds what it was given, is asked first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transfer_cut_off_by_its_connection_is_continued_on_the_next() {
    let (mut f, held) = pair_holding_the_first_chunk().await;
    let payload = bytes::Bytes::from(vec![0x7B; TWO_CHUNKS]);
    let transfer = uuid::Uuid::now_v7();

    cut_off_after_its_first_chunk(&mut f, held, transfer, &payload).await;
    assert_eq!(f.router.bulk_suspensions.lock()[0].held.chunks, 1);

    let second = f.connect_again().await;
    let delivered = second.resume_bulk(1, transfer, payload.clone(), TEST_TIMEOUT).await.expect("the continued transfer is acknowledged");
    assert_eq!((delivered.bytes_transferred, delivered.chunks), (bytes_of(&payload), 2));

    transfers_completed(&f.router, 1).await;
    assert_eq!(given(&f), [(transfer, 0), (transfer, 1)], "each chunk given once, across the two connections");
    let asked = f.router.bulk_resumes.lock();
    assert_eq!((asked.len(), asked[0].transfer_id, asked[0].held.chunks), (1, transfer, 1), "the application was asked, once");
}

/// A receiving application that no longer holds what an earlier
/// connection gave it refuses the resume with its own reason: the
/// transfer is kept no longer, and is sent anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_the_receiving_application_refuses_is_sent_anew() {
    let (mut f, held) = pair_holding_the_first_chunk().await;
    let payload = bytes::Bytes::from(vec![0x4E; TWO_CHUNKS]);
    let transfer = uuid::Uuid::now_v7();

    cut_off_after_its_first_chunk(&mut f, held, transfer, &payload).await;
    *f.router.refuse_resumes.lock() = Some(FailureCode::Application(9));

    let second = f.connect_again().await;
    let refused = second.resume_bulk(1, transfer, payload.clone(), TEST_TIMEOUT).await;
    assert!(matches!(refused, Err(BulkError::ResumeRefused { reason_code: FailureCode::Application(9) })), "{refused:?}");
    // Kept no longer: a second resume finds nothing.
    let again = second.resume_bulk(1, transfer, payload.clone(), TEST_TIMEOUT).await;
    assert!(matches!(again, Err(BulkError::ResumeRefused { reason_code: FailureCode::TransferIdUnknown })), "{again:?}");

    let delivered = second.send_bulk(1, transfer, payload.clone(), TEST_TIMEOUT).await.expect("sent anew, it is acknowledged");
    assert_eq!(delivered.chunks, 2);
}

/// Without RESUME negotiated nothing is kept: a cancelled transfer ends,
/// its sender is told what was held and that it is not kept, and a resume
/// is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_that_did_not_negotiate_resume_keeps_nothing() {
    let f = connected_pair_with_config(IpcFixtureConfig { receive_windows: Some(ROOMY), ..IpcFixtureConfig::for_test() }).await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(3, 0x70);

    interrupted_after_its_first_chunk(&f, &peer, 3, &transfer).await;
    assert_eq!(stated(&f), [(3, transfer.id, Held { kept_for_ms: 0, ..ONE_CHUNK_KEPT })], "held, and not kept");
    let (_, ended) = received(&f).await;
    assert!(matches!(ended, Err(BulkError::TransferFailed { reason: "cancelled by the sender", .. })), "{ended:?}");

    let refused = f.bulk_sender().resume(3, transfer.id, bytes::Bytes::from(transfer.content())).await;
    assert!(matches!(refused, Err(BulkSendError::ResumeRefused(FailureCode::CapabilityMismatch))), "{refused:?}");
}
