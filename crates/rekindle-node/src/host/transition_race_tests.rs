//! #113 invariants I1-I2 on a real Host: a peer's message is replayed
//! through its real handler (`replay_unprocessed`) inside the window a
//! user action leaves open, built exactly (no timing): the friendship
//! ends where the committed action put it.

use rekindle_codec::capnp_codec::direct::DirectBody;
use rekindle_transport::operations::direct::replay_unprocessed;
use rekindle_types::friend_store::FriendshipState;

use super::adapters::friends::HostFriends;
use super::direct_tests::{ann, pending};
use super::game_totals_tests::{accept, open_session};
use super::Host;

/// Our stored friendship with `peer`.
pub(super) async fn stored(
    host: &Host,
    owner: [u8; 32],
    peer: [u8; 32],
) -> Option<FriendshipState> {
    let (o, p) = (hex::encode(owner), hex::encode(peer));
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            Ok(rekindle_db::repo::friends::load_all(conn, &o)?
                .into_iter()
                .find(|f| f.public_key == p)
                .map(|f| f.friendship_state))
        })
        .await
        .unwrap()
}

/// Ann, holding a session with Bob (a friendship that ended and that she
/// asked to start again, E2.5h keeps its sessions), whose request she
/// sent: Bob `pending_out` on her side, stored and projected.
async fn asked_again(
    dir: &tempfile::TempDir,
    theirs: &tempfile::TempDir,
) -> (std::sync::Arc<Host>, [u8; 32], [u8; 32]) {
    let (host, owner) = ann(dir).await;
    let (other, bob) = ann(theirs).await;
    open_session(&host, owner, &other, bob).await;
    let (o, b) = (hex::encode(owner), hex::encode(bob));
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            conn.execute(
                "UPDATE friends SET friendship_state = 'pending_out' \
                 WHERE owner_key = ?1 AND public_key = ?2",
                (&o, &b),
            )
            .map(drop)
        })
        .await
        .unwrap();
    if let Some(f) = host
        .ctx
        .session
        .write()
        .as_mut()
        .and_then(|s| s.friends.get_mut(&hex::encode(bob)))
    {
        f.friendship_state = FriendshipState::PendingOut;
    }
    (host, owner, bob)
}

/// Mid-removal: Ann's removal of Bob has committed (his row `removing`)
/// while her projection still says `pending_out`, the state a removal
/// leaves between its commit and its projection update.
async fn mid_removal(host: &Host, owner: [u8; 32], bob: [u8; 32]) {
    let (o, b) = (hex::encode(owner), hex::encode(bob));
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            conn.execute(
                "UPDATE friends SET friendship_state = 'removing' \
                 WHERE owner_key = ?1 AND public_key = ?2",
                (&o, &b),
            )
            .map(drop)
        })
        .await
        .unwrap();
}

/// Replay `message` from Bob through its real handler, his request of
/// Ann's waiting, with her removal committed first (`removed`) or not (the
/// control); Bob's stored state after.
async fn replayed(message: &DirectBody, removed: bool) -> Option<FriendshipState> {
    let (dir, theirs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (host, owner, bob) = asked_again(&dir, &theirs).await;
    pending(&host, owner, bob, 1, message).await;
    if removed {
        mid_removal(&host, owner, bob).await;
    }
    replay_unprocessed(&HostFriends::of(&host.ctx)).await;
    stored(&host, owner, bob).await
}

/// Late accept across a removal (finding 2 of the third #113 review), a
/// regression guard: Ann's removal of Bob has committed but her projection
/// still says her request is waiting when his accept is handled. The
/// handler reads the stored state under the gate and leaves him removed.
/// (Before #113 replay admission already refused this accept, reading the
/// stored state, so this window did not reproduce a failure there; the
/// guard keeps the handler itself from depending on that.) The control
/// (no removal) shows the replay reaches the handler.
#[tokio::test]
async fn a_late_accept_across_a_removal_leaves_it_removed() {
    assert_eq!(
        replayed(&accept(), false).await,
        Some(FriendshipState::Accepted),
        "control: his accept is applied"
    );
    assert_eq!(
        replayed(&accept(), true).await,
        Some(FriendshipState::Removing),
        "removed, not accepted again"
    );
}
