use super::*;

#[test]
fn the_dispatch_after_a_delayed_report_reimports_even_if_the_id_was_reused() {
    let mut cache = PeerImports::default();
    let blob = b"publication";
    let import = || Ok::<_, ()>(7);
    assert_eq!(cache.get_or_import(blob, import), Ok(7));
    cache.forget_after_failure(&7);
    assert_eq!(cache.get_or_import(blob, import), Ok(7));
    assert!(!cache.take_reimported(&7), "the callback has not run yet");
    assert_eq!(cache.reported_dead(&7), Some(blob.to_vec()));
    assert_eq!(
        cache.reported_dead(&7),
        None,
        "the event is already recorded"
    );
    assert_eq!(cache.get_or_import(blob, import), Ok(7));
    assert!(cache.take_reimported(&7));
    assert!(!cache.take_reimported(&7));
}

#[test]
fn rotating_away_from_reported_routes_cannot_grow_history_indefinitely() {
    let mut cache = PeerImports::default();
    for id in 0..RECENT_IMPORTS * 2 {
        let blob = id.to_le_bytes();
        assert_eq!(cache.get_or_import(&blob, || Ok::<_, ()>(id)), Ok(id));
        assert_eq!(cache.reported_dead(&id), Some(blob.to_vec()));
    }
    assert_eq!(cache.recent.len(), RECENT_IMPORTS);
    assert_eq!(cache.recent_order.len(), RECENT_IMPORTS);
    assert_eq!(
        cache.get_or_import(&0usize.to_le_bytes(), || Ok::<_, ()>(0)),
        Ok(0)
    );
    assert!(!cache.take_reimported(&0), "the oldest notice aged out");
}
