use rekindle_db::repo::group_ring::quota::{group_starts, Start};

use super::{
    canonical_roster, fixture, member, pending, rendezvous_mint, DirectBody, FriendHost,
    HostFriends, HostGroupDm, RingStart,
};

#[tokio::test]
async fn three_concurrent_callers_share_the_receive_group_quota() {
    let fixture = fixture().await;
    let peers = [6, 7, 8]
        .map(|byte| rekindle_crypto::Identity::from_secret_bytes(&[byte; 32]).public_key_bytes());
    for peer in peers {
        super::befriend(&fixture.host, fixture.owner, peer).await;
    }
    let group_id = [17; 16];
    let host = HostFriends::of(&fixture.host.ctx);
    let deps = HostGroupDm::open(&host).unwrap();
    let owner = hex::encode(fixture.owner);
    let roster = peers
        .iter()
        .zip(['d', 'e', 'f'])
        .map(|(peer, name)| member(hex::encode(peer), name))
        .collect();
    let group = rekindle_dm::create(
        &deps,
        group_id,
        "Squad",
        member(owner.clone(), 'a'),
        roster,
        &format!("VLD0:{}", "Q".repeat(43)),
        &rendezvous_mint(),
    )
    .await
    .unwrap()
    .group;
    let now = host.clock().now_ms_i64();
    for (peer, nonce) in peers.into_iter().zip([1, 2, 3]) {
        let offer = RingStart {
            group: group_id,
            initiator: hex::encode(peer),
            nonce: [nonce; 16],
            expires: now + 30_000,
            kind: 0,
            invitees: vec![owner.clone()],
            roster: canonical_roster(group.roster.members()),
        }
        .offer(0)
        .unwrap();
        pending(
            &fixture.host,
            fixture.owner,
            peer,
            u32::from(nonce),
            &DirectBody::RingOffer(offer),
        )
        .await;
    }
    let replay = || super::direct::replay_unprocessed(&host);
    tokio::join!(replay(), replay(), replay());
    let count = fixture
        .host
        .ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            let tx = conn.transaction()?;
            let query = Start {
                owner: &owner,
                group_id: &group_id,
                call_id: "",
                initiator: "",
            };
            group_starts(&tx, &query, now - 1)
        })
        .await
        .unwrap();
    assert_eq!(count, 2);
}
