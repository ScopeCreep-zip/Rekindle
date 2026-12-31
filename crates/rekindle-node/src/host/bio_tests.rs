//! Our bio through the Host (plan E7.2): `ProfileSetBio` stores it and
//! sends a ratchet-sealed `ProfileBio` to every accepted friend, whose copy
//! reads back as `FriendBioGet`; blank removes it on both ends; past 190
//! characters is refused.

use rekindle_codec::capnp_codec::direct::DmTypeId;
use rekindle_ipc::protocol::profile::{BioGet, FriendBioGet, SetBio};
use rekindle_ipc::protocol::IpcResponse;
use rekindle_transport::operations::direct::receive;
use rekindle_transport::operations::dm::handshake::client_prefix;

use super::adapters::friends::HostFriends;
use super::direct_tests::ann;
use super::game_totals_tests::{datagram, open_session, run};
use super::test_fixtures::ask;
use super::Host;

/// `owner`'s `ProfileBio` rows, oldest first.
async fn bio_rows(host: &Host, owner: [u8; 32]) -> Vec<rekindle_db::repo::outbox::Row> {
    let o = hex::encode(owner);
    let prefix = client_prefix(DmTypeId::ProfileBio);
    let rows = host
        .ctx
        .db
        .current()
        .unwrap()
        .call(move |c| rekindle_db::repo::outbox::prefix_rows(c, &o, ""))
        .await
        .unwrap();
    rows.into_iter()
        .filter(|row| row.client_id.starts_with(&prefix))
        .collect()
}

#[tokio::test]
async fn a_bio_reaches_each_friend_and_blank_clears_it() {
    let dirs = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let (host, owner) = ann(&dirs[0]).await;
    let (bob_host, bob) = ann(&dirs[1]).await;
    open_session(&host, owner, &bob_host, bob).await;
    let anns = || FriendBioGet {
        public_key: hex::encode(owner),
    };
    let quake = "Quake 3 since '99";

    let bio = "x".repeat(191);
    let (answer, class) = run(&host, SetBio { bio }).await;
    assert!(
        matches!(answer, IpcResponse::Error { code: 400, .. }),
        "{answer:?}"
    );
    assert_eq!(class, None, "refused before any review");

    // Routine: `ask` takes no review.
    let stored = ask(&host, SetBio { bio: quake.into() }).await;
    assert_eq!(stored.as_deref(), Some(quake));
    assert_eq!(ask(&host, BioGet).await.as_deref(), Some(quake));
    let rows = bio_rows(&host, owner).await;
    assert_eq!(rows.len(), 1, "one to the accepted friend");
    assert!(rows[0].stream.ends_with(&hex::encode(bob)));
    assert_eq!(ask(&bob_host, anns()).await, None);
    receive(&HostFriends::of(&bob_host.ctx), &datagram(&rows[0])).await;
    assert_eq!(ask(&bob_host, anns()).await.as_deref(), Some(quake));

    assert_eq!(ask(&host, SetBio { bio: " ".into() }).await, None);
    assert_eq!(ask(&host, BioGet).await, None);
    let rows = bio_rows(&host, owner).await;
    assert_eq!(rows.len(), 2, "the removal is sent too");
    receive(&HostFriends::of(&bob_host.ctx), &datagram(&rows[1])).await;
    assert_eq!(ask(&bob_host, anns()).await, None);
}
