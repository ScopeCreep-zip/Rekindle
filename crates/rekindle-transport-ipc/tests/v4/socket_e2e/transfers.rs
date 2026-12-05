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
//! The floor these hold the transport to: "Prior art: reliable transfers
//! multiplexed over one session" in the plan (SCTP's TSN map and SACK
//! handling, QUIC's stream identity, final size and STOP_SENDING).

use std::time::Duration;

use rekindle_transport_ipc::v4::client::BulkError;
use rekindle_transport_ipc::v4::codec::stream::{cancel, fin, open};
use rekindle_transport_ipc::v4::wire::clearance::Clearance;
use rekindle_transport_ipc::v4::wire::failure::FailureCode;
use rekindle_transport_ipc::v4::wire::frame_kind::StreamKind;
use rekindle_transport_ipc::v4::wire::outbound::{OutboundFrame, Payload, StreamPayload};

use super::harness::*;

/// The server end, sending stream frames as a peer.
struct Peer(rekindle_transport_ipc::v4::wire::outbound::OutboundSender);

impl Peer {
    fn of(f: &IpcFixture) -> Self {
        Self(f.outbound_tx())
    }

    fn send(&self, stream_id: u8, kind: StreamKind, chunk_index: u32, payload: StreamPayload) {
        self.0
            .send(OutboundFrame::Data { stream_id, kind, chunk_index, payload })
            .expect("the server's connection is open");
    }

    fn open(&self, stream_id: u8, transfer: &Transfer) {
        let open = open::StreamOpenPayload {
            transfer_id: transfer.id,
            expected_total_bytes: transfer.total_bytes(),
            expected_chunk_count: transfer.chunk_count(),
            chunk_size: 256,
            content_hash: transfer.content_hash(),
            lineage_kind: 0x01,
            dedup_hint: 0x03,
            clearance_required: Clearance::Internal,
            conditions: &[],
        };
        let payload = Payload::try_write(|buf| open::encode(&open, buf)).expect("an OPEN encodes");
        self.send(stream_id, StreamKind::Open, 0, payload);
    }

    fn chunk(&self, stream_id: u8, transfer: &Transfer, index: u32) {
        self.send(stream_id, StreamKind::Payload, index, Payload::copy_of(&transfer.chunks[index as usize]));
    }

    /// STREAM_FIN stating `chunks` chunks, `total_bytes` and `content_hash`.
    fn fin_stating(&self, stream_id: u8, chunks: u32, total_bytes: u64, content_hash: [u8; 32]) {
        let fin = fin::StreamFinPayload {
            total_bytes,
            fault_count: 0,
            final_content_hash: content_hash,
            final_audit_link: [0; 32],
        };
        self.send(stream_id, StreamKind::Fin, chunks, Payload::write(|buf| fin::encode(&fin, buf)));
    }

    fn fin(&self, stream_id: u8, transfer: &Transfer) {
        self.fin_stating(stream_id, transfer.chunk_count(), transfer.total_bytes(), transfer.content_hash());
    }

    fn cancel(&self, stream_id: u8, transfer: &Transfer) {
        let cancel = cancel::StreamCancelPayload { transfer_id: transfer.id, bytes_through: 0, chunks_through: 0 };
        self.send(stream_id, StreamKind::Cancel, 0, Payload::write(|buf| cancel::encode(&cancel, buf)));
    }
}

/// A transfer's content, chunked as its sender chunks it.
struct Transfer {
    id: uuid::Uuid,
    chunks: Vec<Vec<u8>>,
}

impl Transfer {
    /// `count` chunks of 100 bytes, chunk `i` filled with `fill + i`.
    fn new(count: u8, fill: u8) -> Self {
        Self { id: uuid::Uuid::now_v7(), chunks: (0..count).map(|i| vec![fill.wrapping_add(i); 100]).collect() }
    }

    fn chunk_count(&self) -> u32 {
        u32::try_from(self.chunks.len()).expect("a test transfer's chunks fit u32")
    }

    fn total_bytes(&self) -> u64 {
        self.chunks.iter().map(|chunk| chunk.len() as u64).sum()
    }

    fn content(&self) -> Vec<u8> {
        self.chunks.concat()
    }

    /// The Merkle root a sender states: BLAKE3 over the chunk digests.
    fn content_hash(&self) -> [u8; 32] {
        let mut root = blake3::Hasher::new();
        for chunk in &self.chunks {
            root.update(blake3::hash(chunk).as_bytes());
        }
        *root.finalize().as_bytes()
    }
}

/// The next whole inbound transfer the client receives.
async fn received(f: &IpcFixture) -> (u8, Result<Vec<u8>, BulkError>) {
    tokio::time::timeout(TEST_TIMEOUT, f.recv_bulk())
        .await
        .expect("a transfer ends within the deadline")
        .expect("the connection is open")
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
    for index in [2, 0, 0, 3, 2, 1] {
        peer.chunk(2, &transfer, index);
    }
    peer.fin(2, &transfer);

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_fin_may_precede_the_chunks_it_ends() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(3, 0x20);

    peer.open(4, &transfer);
    peer.chunk(4, &transfer, 1);
    peer.fin(4, &transfer);
    peer.chunk(4, &transfer, 2);
    peer.chunk(4, &transfer, 0);

    let (_, content) = received(&f).await;
    assert_eq!(content.expect("the transfer completes"), transfer.content());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn content_that_does_not_prove_the_stated_hash_fails_and_the_sender_is_told() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(2, 0x30);

    peer.open(1, &transfer);
    peer.chunk(1, &transfer, 0);
    peer.chunk(1, &transfer, 1);
    peer.fin_stating(1, transfer.chunk_count(), transfer.total_bytes(), [0xEE; 32]);

    let (stream_id, content) = received(&f).await;
    assert_eq!(stream_id, 1);
    assert!(matches!(content, Err(BulkError::TransferFailed { stream_id: 1, .. })), "got {content:?}");
    eventually("the sender is refused", || !refusals(&f).is_empty()).await;
    assert_eq!(refusals(&f), [(1, FailureCode::ContentHashMismatch)]);
    assert!(f.router.bulk_acknowledgements.lock().is_empty(), "a failed transfer is never acknowledged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_byte_count_other_than_the_content_fails_the_transfer() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(2, 0x38);

    peer.open(1, &transfer);
    peer.chunk(1, &transfer, 0);
    peer.chunk(1, &transfer, 1);
    peer.fin_stating(1, transfer.chunk_count(), transfer.total_bytes() + 1, transfer.content_hash());

    let (_, content) = received(&f).await;
    assert!(matches!(content, Err(BulkError::TransferFailed { .. })), "got {content:?}");
    eventually("the sender is refused", || !refusals(&f).is_empty()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chunk_beyond_the_stated_end_fails_the_transfer() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    let transfer = Transfer::new(4, 0x40);

    peer.open(3, &transfer);
    peer.chunk(3, &transfer, 0);
    peer.chunk(3, &transfer, 3);
    // The end stated below chunk 3, which the receiver already holds.
    peer.fin_stating(3, 2, 200, Transfer { id: transfer.id, chunks: transfer.chunks[..2].to_vec() }.content_hash());

    let (_, content) = received(&f).await;
    assert!(matches!(content, Err(BulkError::TransferFailed { stream_id: 3, .. })), "got {content:?}");
    eventually("the sender is refused", || !refusals(&f).is_empty()).await;
    assert_eq!(refusals(&f), [(3, FailureCode::FrameMalformed)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_stated_end_cannot_change() {
    let f = connected_pair().await;
    let peer = Peer::of(&f);
    // A one-chunk transfer states its end in its OPEN.
    let transfer = Transfer::new(1, 0x48);

    peer.open(5, &transfer);
    peer.fin_stating(5, 2, 200, transfer.content_hash());

    let (_, content) = received(&f).await;
    assert!(matches!(content, Err(BulkError::TransferFailed { stream_id: 5, .. })), "got {content:?}");
    eventually("the sender is refused", || !refusals(&f).is_empty()).await;
    assert_eq!(refusals(&f), [(5, FailureCode::FrameMalformed)]);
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
    peer.fin(7, &next);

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
    f.abandon_bulk(8).await.expect("the connection is open");

    let (_, content) = received(&f).await;
    assert!(matches!(content, Err(BulkError::TransferFailed { stream_id: 8, .. })), "got {content:?}");
    eventually("the sender is refused", || !refusals(&f).is_empty()).await;
    assert_eq!(refusals(&f), [(8, FailureCode::ReceiverAbandoned)]);

    // The stream is free for the sender's next transfer.
    let next = Transfer::new(2, 0x70);
    peer.open(8, &next);
    peer.chunk(8, &next, 0);
    peer.chunk(8, &next, 1);
    peer.fin(8, &next);
    let (_, content) = received(&f).await;
    assert_eq!(content.expect("the next transfer completes"), next.content());
}

/// A receiver that does not let go of the chunks it was delivered holds
/// its sender back, and the transfer is still its to abandon: the sender
/// stops and hears why, and the stream carries the next transfer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sender_whose_transfer_is_abandoned_stops_and_hears_why() {
    use std::sync::Arc;

    use rekindle_transport_ipc::fixture::Gate;
    use rekindle_transport_ipc::v4::bulk::{BulkConfig, BulkResources};

    // Two receive buffers: the application holds one inside its delivery
    // and the next chunk waits behind it in the other, so no further chunk
    // of the six can be read. The transfer cannot complete until the
    // application lets go, however fast the machine.
    let bulk = BulkResources::new(&BulkConfig { workers: 2, recv_buffers: 2, ..BulkConfig::default() })
        .expect("the default policies divide two workers and two buffers");
    let f = connected_pair_with_config(IpcFixtureConfig { bulk: Some(bulk), ..IpcFixtureConfig::for_test() }).await;
    let handle = f.conn_handle.lock().clone().expect("the server holds the connection");
    let held = Arc::new(Gate::default());
    *f.router.bulk_chunk_gate.lock() = Some(Arc::clone(&held));
    let payload = vec![0xA5; 96 * 1024 * 1024];

    let abandon = async {
        eventually("the server receives the first chunk", || !f.router.bulk_chunks.lock().is_empty()).await;
        handle.abandon_inbound(9).await.expect("the connection is open");
    };
    let (result, ()) = tokio::join!(f.send_bulk(9, &payload, Duration::from_secs(60)), abandon);
    // The application returns from its deliveries: the chunks still in
    // flight are read, and belong to no transfer.
    *f.router.bulk_chunk_gate.lock() = None;
    held.open();

    match result {
        Err(BulkError::PeerRejected { reason }) => assert!(reason.contains("ReceiverAbandoned"), "reason: {reason}"),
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
