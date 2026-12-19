//! Our read marker rides our DM chain (plan E2.5, D22/D23): its row's
//! attempt runs the marker's gate again just before the append
//! (`dm::receipts::leaves`). A marker that may not go is dropped, never
//! deferred, so it cannot hold the ordered `dm` stream back. One dropped
//! while Invisible puts its position back on the coalescer, which commits
//! it again on leaving Invisible; one dropped for the setting or the
//! friendship is gone.

use rekindle_codec::capnp_codec::direct::{DirectBody, ReadUpTo};
use rekindle_ipc::protocol::IpcRequest;
use rekindle_transport::operations::dm::{ack, outbox};
use rekindle_types::message::SendState;
use rekindle_types::presence::SessionStatus;

use super::adapters::friends::HostFriends;
use super::direct_tests::ann;
use super::game_totals_tests::run;
use super::receive_tests::accepted;
use super::Host;

const BOB: [u8; 32] = [7; 32];
const POSITION: u64 = 7;

fn marker() -> Vec<u8> {
    outbox::payload(&DirectBody::ReadUpTo(ReadUpTo {
        stream_seq: POSITION,
    }))
    .unwrap()
}

/// Our read receipts setting, set as the user sets it (its intent
/// acknowledged).
async fn receipts(host: &Host, enabled: bool) {
    let (answer, _) = run(host, IpcRequest::SetReadReceiptsEnabled { enabled }).await;
    assert!(
        matches!(answer, rekindle_ipc::protocol::IpcResponse::Ok { .. }),
        "{answer:?}"
    );
}

/// The attempt of our marker row to Bob, not yet on the chain.
async fn attempt(host: &Host) -> Vec<outbox::Attempt> {
    let payload = marker();
    let row = outbox::RowAttempt {
        stream_seq: 1,
        state: SendState::Queued,
        sent_at: None,
        payload: &payload,
    };
    outbox::attempt(&HostFriends::of(&host.ctx), &hex::encode(BOB), &[row]).await
}

/// Our `dm` rows to Bob that carry the marker.
async fn markers_queued(host: &Host, owner: [u8; 32]) -> usize {
    let (owner, stream) = (hex::encode(owner), format!("dm:{}", hex::encode(BOB)));
    let rows = host
        .ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, &stream))
        .await
        .unwrap();
    let marker = marker();
    rows.iter().filter(|row| row.payload == marker).count()
}

fn dropped(outcomes: &[outbox::Attempt]) -> bool {
    matches!(outcomes, [outbox::Attempt::Superseded(_)])
}

#[tokio::test]
async fn a_marker_attempted_while_invisible_is_dropped_and_its_position_kept() {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = ann(&dir).await;
    accepted(&host, owner, BOB).await;
    receipts(&host, true).await;
    host.ctx
        .own_presence
        .set_status(SessionStatus::Invisible)
        .await;

    assert!(
        dropped(&attempt(&host).await),
        "nothing is appended while Invisible"
    );
    let friends = HostFriends::of(&host.ctx);
    ack::flush_held(&friends).await;
    assert_eq!(
        markers_queued(&host, owner).await,
        0,
        "still held while Invisible"
    );

    host.ctx
        .own_presence
        .set_status(SessionStatus::Online)
        .await;
    ack::flush_held(&friends).await;
    assert_eq!(
        markers_queued(&host, owner).await,
        1,
        "the position held back is committed to the chain on leaving Invisible"
    );
}

#[tokio::test]
async fn a_marker_attempted_with_receipts_off_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = ann(&dir).await;
    accepted(&host, owner, BOB).await;
    receipts(&host, false).await;

    assert!(
        dropped(&attempt(&host).await),
        "no append with the setting off"
    );
    receipts(&host, true).await;
    ack::flush_held(&HostFriends::of(&host.ctx)).await;
    assert_eq!(
        markers_queued(&host, owner).await,
        0,
        "nothing was held back"
    );
}

#[tokio::test]
async fn a_marker_attempted_to_a_peer_no_longer_a_friend_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = ann(&dir).await;
    receipts(&host, true).await;

    assert!(
        dropped(&attempt(&host).await),
        "no append to a peer who is not a friend"
    );
    ack::flush_held(&HostFriends::of(&host.ctx)).await;
    assert_eq!(
        markers_queued(&host, owner).await,
        0,
        "nothing was held back"
    );
}
