//! The real-app suite's damaged-post switch (`host::webdriver`): armed,
//! the next received post fails its real AEAD and is stored damaged; the
//! one after it opens normally.

use super::channel_change_tests::{reader, reload};
use super::channel_held_tests::post;
use crate::host::adapters::channel::ingest::Ingested;
use crate::host::adapters::channel::HostChannel;

#[tokio::test]
async fn an_armed_switch_damages_only_the_next_post() {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = reader(&dir).await;
    let channel = HostChannel::new(&host.ctx);
    host.arm_damage_next_post();

    let damaged = post("m2", 2, "flipped");
    let ingested = channel.ingest(damaged.clone()).await.unwrap();
    assert_eq!(ingested, Ingested::Undecryptable, "the real AEAD failed");
    assert!(
        channel.store_undecryptable(damaged).await.unwrap(),
        "its key is held: stored damaged"
    );

    let ingested = channel.ingest(post("m3", 3, "intact")).await.unwrap();
    assert_eq!(
        ingested,
        Ingested::Stored {
            body: "intact".into(),
            blurred: false
        },
        "the switch is spent: the next post opens"
    );
    assert_eq!(
        reload(&host, &owner).await,
        [
            ("first".into(), None),
            (String::new(), None),
            ("intact".into(), None)
        ],
        "the damaged post is a row without its body, between the others"
    );
    host.shutdown().await.unwrap();
}
