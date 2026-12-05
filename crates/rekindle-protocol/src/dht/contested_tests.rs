//! The profile through a real pool whose sets settle on ours over a rival
//! at our seq (Veilid 0.5.8 `set_value.rs:753-760`, plan
//! VU1 decision 4): the write is stored, not superseded.

use std::sync::Arc;

use rekindle_record_pool::test_support::{pool_on, Contest, MemDht};
use rekindle_records::port::{RecordValue, SetOutcome};

use super::profile::{create_profile, publish_profile_fields, ProfileFields};

/// `profile.rs`: a profile write that settles on ours is not a miss (it
/// logged "another device won" and was counted as the first miss).
#[tokio::test]
async fn a_profile_published_onto_contested_subkeys_is_landed() {
    let dht = Arc::new(MemDht::default());
    let pool = pool_on(Arc::clone(&dht));
    dht.contest(Contest::Ours);
    let fields = ProfileFields {
        display_name: "Ida",
        status_message: "hi",
        prekey_records: None,
        route_blob: b"route",
    };
    let (_, key, _, publication) = create_profile(&*pool, fields).await.unwrap();
    assert_eq!(publication.fields, SetOutcome::Landed);
    assert!(publication.route_landed);

    let publication = publish_profile_fields(&*pool, &key, fields).await;
    assert!(
        publication.route_landed,
        "our already stored route still counts"
    );
}

#[tokio::test]
async fn a_held_profile_does_not_report_its_superseded_route_as_landed() {
    let dht = Arc::new(MemDht::default());
    let pool = pool_on(Arc::clone(&dht));
    let fields = ProfileFields {
        display_name: "Ida",
        status_message: "hi",
        prekey_records: None,
        route_blob: b"original route",
    };
    let (_, key, _, _) = create_profile(&*pool, fields).await.unwrap();

    // The profile remains open while another writer's value wins the set.
    dht.contest(Contest::Rival {
        data: b"rival route".to_vec(),
        writer: "another device".to_owned(),
    });
    let publication = publish_profile_fields(
        &*pool,
        &key,
        ProfileFields {
            route_blob: b"replacement route",
            ..fields
        },
    )
    .await;
    assert!(matches!(
        publication.fields.unwrap(),
        SetOutcome::Superseded(RecordValue { data, .. }) if data == b"rival route"
    ));
    assert!(!publication.route_landed);
}
