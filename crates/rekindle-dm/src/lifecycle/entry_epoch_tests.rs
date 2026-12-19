//! A member's entry opens with the key of the epoch it names: a newer
//! epoch waits for its key, an older one opens while its key is held and is
//! refused when that key was never held or was dropped.

use super::*;

#[tokio::test]
async fn a_newer_epoch_waits_for_its_key_and_stale_keys_are_refused() {
    let (ann, bea, _cy, gid) = three().await;
    let rotated = rotate_own_key(&ann, &gid).await.expect("rotate");
    let ahead = seal_for_send(&ann, &gid, b"x").await.expect("seal");
    assert!(matches!(
        open_received(&bea, &ann.id(), &ahead).await,
        Err(DmError::KeyMissing { epoch: 1, .. })
    ));
    assert_eq!(
        on_member_key(&bea, &ann.id(), &rotated.frame)
            .await
            .expect("key"),
        None
    );
    assert_eq!(
        open_received(&bea, &ann.id(), &ahead).await.expect("open"),
        b"x"
    );
    let mut stale = rotated.frame.clone();
    stale.epoch = 0;
    assert!(matches!(
        on_member_key(&bea, &ann.id(), &stale).await,
        Err(DmError::StaleEpoch { .. })
    ));
}

#[tokio::test]
async fn an_entry_opens_with_the_key_of_its_own_epoch_while_held() {
    let (ann, bea, _cy, gid) = three().await;
    let at_zero = seal_for_send(&ann, &gid, b"zero").await.expect("seal");
    // Ann rotates twice; Bea receives only the second key, so she holds
    // Ann's epochs 0 and 2 and never 1.
    rotate_own_key(&ann, &gid).await.expect("rotate");
    let at_one = seal_for_send(&ann, &gid, b"one").await.expect("seal");
    let second = rotate_own_key(&ann, &gid).await.expect("rotate");
    let at_two = seal_for_send(&ann, &gid, b"two").await.expect("seal");
    assert_eq!((at_one.epoch, at_two.epoch), (1, 2));
    on_member_key(&bea, &ann.id(), &second.frame)
        .await
        .expect("key");
    assert_eq!(
        open_received(&bea, &ann.id(), &at_two).await.expect("open"),
        b"two"
    );
    // Older than the newest and held: opens with its own epoch's key.
    assert_eq!(
        open_received(&bea, &ann.id(), &at_zero)
            .await
            .expect("open"),
        b"zero"
    );
    // Older than the newest and never held: refused.
    assert!(matches!(
        open_received(&bea, &ann.id(), &at_one).await,
        Err(DmError::StaleEpoch { got: 1, current: 2 })
    ));
}
