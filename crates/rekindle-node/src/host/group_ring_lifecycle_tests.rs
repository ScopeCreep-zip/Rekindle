use std::time::Duration;

use rekindle_transport::operations::friend::ParticipantGate;

use super::{fixture, DirectBody, HostFriends};

#[tokio::test]
async fn a_ring_requires_a_live_consumer() {
    let f = fixture().await;
    let internal = f.host.ctx.journal.subscribe_internal();
    let cursor = f.cursor();
    f.replay(f.friend, 91, DirectBody::RingOffer(f.offer.clone()))
        .await;
    assert_eq!(f.incoming_since(cursor), 0);
    assert!(!f.host.owns_group_ring(&f.offer.binding.call_id).await);
    drop(internal);
}

#[tokio::test]
async fn a_mute_beats_publication_during_the_claim() {
    let f = fixture().await;
    let _events = f.host.ctx.journal.subscribe(None);
    let cursor = f.cursor();
    let peer = hex::encode(f.friend);
    let gate = ParticipantGate::lock(&HostFriends::of(&f.host.ctx), &peer).await;
    let mut mute = std::pin::pin!(f.host.mute_caller_temp(peer, 60_000));
    assert!(futures::poll!(&mut mute).is_pending());

    let mut offer = std::pin::pin!(f.replay(f.friend, 92, DirectBody::RingOffer(f.offer.clone())));
    let owner = hex::encode(f.owner);
    let db = f.host.ctx.db.current().unwrap();
    let claimed = async {
        loop {
            let owner = owner.clone();
            if db
                .call(move |conn| rekindle_db::repo::group_ring::next_prune(conn, &owner, 60_000))
                .await
                .unwrap()
                .is_some()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        () = &mut offer => panic!("the offer reached publication before taking the peer gate"),
        result = tokio::time::timeout(Duration::from_secs(3), claimed) => result.unwrap(),
    }
    drop(gate);
    mute.await;
    offer.await;
    assert_eq!(f.incoming_since(cursor), 0);
    assert!(!f.host.owns_group_ring(&f.offer.binding.call_id).await);
}

#[tokio::test]
async fn the_expiry_cap_uses_the_persisted_arrival_time() {
    let f = fixture().await;
    let _events = f.host.ctx.journal.subscribe(None);
    let cursor = f.cursor();
    let body = DirectBody::RingOffer(f.offer.clone());
    use super::super::direct_tests::pending_at;
    let arrival = f.offer.binding.expires_at_ms - 60_001;
    let host = HostFriends::of(&f.host.ctx);
    pending_at(&f.host, f.owner, f.friend, 95, &body, arrival).await;
    super::direct::replay_unprocessed(&host).await;
    assert_eq!(f.incoming_since(cursor), 0);
    pending_at(&f.host, f.owner, f.friend, 96, &body, arrival + 1).await;
    super::direct::replay_unprocessed(&host).await;
    assert_eq!(f.incoming_since(cursor), 1);
}
