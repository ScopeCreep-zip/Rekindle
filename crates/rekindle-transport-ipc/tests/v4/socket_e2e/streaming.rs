//! Shared-memory streaming over a real socket, in both directions: a frame
//! written to an arena slot by one end is read by the other from the same
//! memory, and its slot returned.
//!
//! The listener's frames reach the dialler's application (`IpcClient::recv`
//! as `Inbound::ArenaWrite`); the dialler's reach the listener's router
//! (`on_arena_write`).

#![cfg(target_os = "linux")]

use std::time::Duration;

use rekindle_transport_ipc::v4::streaming::send::{StreamingSendResult, StreamingSender};

use super::harness::*;

/// Larger than the inline tier takes, so it goes to the arena.
const FRAME: usize = 128 * 1024;
const ARRIVAL: Duration = Duration::from_secs(5);

/// The listener's sender on `f`'s connection. The listener's handle exists
/// once it has answered a request.
async fn listener_sender(f: &IpcFixture) -> StreamingSender {
    f.send_request(b"arena-ready", TEST_TIMEOUT).await.expect("the session answers");
    let sender = f.streaming_sender().expect("the fixture negotiates SHARED_ARENA");
    assert!(sender.has_arena());
    sender
}

/// Send `frame` through the arena, waiting for a slot the peer returns
/// when all are held.
async fn send_via_arena(sender: &StreamingSender, frame: &[u8]) {
    let sent = tokio::time::timeout(ARRIVAL, sender.send_frame_when_free(frame)).await;
    assert!(
        matches!(sent, Ok(Ok(StreamingSendResult::SentViaArena(_)))),
        "a {FRAME}-byte frame goes to the arena within {ARRIVAL:?}: {sent:?}",
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_frame_the_listener_streams_reaches_the_diallers_application_intact() {
    let f = connected_pair().await;
    let sender = listener_sender(&f).await;
    let frame = payload(FRAME);
    send_via_arena(&sender, &frame).await;
    assert_eq!(arena_writes(&f, 1, ARRIVAL).await, [frame]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_beyond_the_arenas_slots_all_arrives_as_slots_are_returned() {
    let f = connected_pair().await;
    let sender = listener_sender(&f).await;
    let frame = payload(FRAME);
    // More frames than the arena has slots: each later one needs a slot the
    // dialler has returned.
    const BURST: usize = 120;
    let receiving = async { arena_writes(&f, BURST, ARRIVAL * 4).await };
    let sending = async {
        for _ in 0..BURST {
            send_via_arena(&sender, &frame).await;
        }
    };
    let (received, ()) = tokio::join!(receiving, sending);
    assert_eq!(received.len(), BURST);
    assert!(received.iter().all(|data| *data == frame));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_frame_the_dialler_streams_reaches_the_listeners_router_intact() {
    let mut f = connected_pair().await;
    let client = f.take_client();
    let sender = client.streaming_sender().expect("the dialler offers its own arena").clone();
    let frame = payload(FRAME);
    send_via_arena(&sender, &frame).await;

    settles_within(ARRIVAL, || !f.router.arena_writes.lock().is_empty()).await;
    let delivered: Vec<Vec<u8>> = f.router.arena_writes.lock().iter().map(|write| write.data.clone()).collect();
    assert_eq!(delivered, [frame]);
    client.shutdown().await;
}

/// The inode a descriptor names: two descriptors of one buffer share it.
fn inode(fd: &impl std::os::unix::io::AsFd) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let file = std::fs::File::from(fd.as_fd().try_clone_to_owned().expect("the descriptor is open"));
    file.metadata().expect("fstat").ino()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dmabuf_reaches_the_diallers_application_with_its_descriptors() {
    use std::os::unix::io::AsFd;

    use rekindle_transport_ipc::v4::client::Inbound;
    use rekindle_transport_ipc::v4::streaming::dmabuf::{DmaBufPlane, DmaBufRef, Planes};
    use rekindle_transport_ipc::v4::streaming::memfd::create_arena_memfd;

    let f = connected_pair().await;
    let sender = listener_sender(&f).await;
    // Any descriptor crosses as a DMA-BUF's does; a memfd stands in.
    let (buffer, fence) = (create_arena_memfd("buffer", 4096).unwrap(), create_arena_memfd("fence", 4096).unwrap());
    let fenced = DmaBufRef {
        pts: 5, width: 64, height: 64, fourcc: 0x3231_564E, modifier: 0,
        planes: Planes::new(&[DmaBufPlane { stride: 64, offset: 0 }]).unwrap(),
        payload_id: 1,
    };
    let bare = DmaBufRef { payload_id: 2, ..fenced };
    let with_fence = sender.send_dmabuf(buffer.as_fd(), Some(fence.as_fd()), &fenced).await;
    assert!(matches!(with_fence, Ok(StreamingSendResult::SentViaDmaBuf)), "{with_fence:?}");
    let without = sender.send_dmabuf(buffer.as_fd(), None, &bare).await;
    assert!(matches!(without, Ok(StreamingSendResult::SentViaDmaBuf)), "{without:?}");

    let mut delivered = Vec::new();
    while delivered.len() < 2 {
        match tokio::time::timeout(ARRIVAL, f.recv()).await.expect("a DMA-BUF arrives") {
            Some(Inbound::DmaBuf { dmabuf, buffer, fence }) => delivered.push((dmabuf, buffer, fence)),
            Some(_) => {}
            None => panic!("the session ended"),
        }
    }
    let (first, first_buffer, first_fence) = &delivered[0];
    assert_eq!(*first, fenced);
    assert_eq!(inode(first_buffer), inode(&buffer));
    assert_eq!(first_fence.as_ref().map(inode), Some(inode(&fence)));
    let (second, second_buffer, second_fence) = &delivered[1];
    assert_eq!(*second, bare);
    assert_eq!(inode(second_buffer), inode(&buffer));
    assert!(second_fence.is_none());
}

#[tokio::test]
async fn a_small_payload_is_left_to_the_inline_tier() {
    let f = connected_pair().await;
    let sender = listener_sender(&f).await;
    let result = sender.send_frame(&[0xAA; 1024]).await.expect("send_frame");
    assert!(matches!(result, StreamingSendResult::UseInline), "{result:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn streaming_continues_across_a_key_rotation() {
    let f = connected_pair().await;
    let sender = listener_sender(&f).await;
    let frame = payload(FRAME);

    for _ in 0..3 {
        send_via_arena(&sender, &frame).await;
    }
    f.rotate_keys().await.expect("rotation during streaming");
    for _ in 0..3 {
        send_via_arena(&sender, &frame).await;
    }

    let received = arena_writes(&f, 6, ARRIVAL).await;
    assert_eq!(received.len(), 6);
    assert!(received.iter().all(|data| *data == frame));
    f.send_request(b"alive-after-streaming-rotation", TEST_TIMEOUT).await.expect("the session carries requests");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn streaming_and_a_bulk_transfer_run_together() {
    let f = connected_pair().await;
    let sender = listener_sender(&f).await;
    let frame = payload(FRAME);
    const FRAMES: usize = 30;

    let streaming = async {
        for _ in 0..FRAMES {
            send_via_arena(&sender, &frame).await;
        }
    };
    let receiving = arena_writes(&f, FRAMES, ARRIVAL * 2);
    let content = vec![0xDD; 2 * 1024 * 1024];
    let bulk = f.send_bulk(0, &content, Duration::from_secs(15));
    let ((), received, bulk) = tokio::join!(streaming, receiving, bulk);

    bulk.expect("the transfer completes alongside streaming");
    transfers_completed(&f.router, 1).await;
    assert_eq!(f.router.bulk_completes.lock().len(), 1);
    assert_eq!(received.len(), FRAMES);
    assert!(received.iter().all(|data| *data == frame));
}
