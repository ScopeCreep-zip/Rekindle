use super::PeerRegistry;

/// A failure of the route a send used removes only that blob: the
/// route cached since stays (live finding CR2).
#[tokio::test]
async fn a_failed_blob_never_evicts_the_route_cached_since() {
    let mut registry = PeerRegistry::new(900, 3, 30);
    registry.cache_route("peer", b"old".to_vec());
    registry.cache_route("peer", b"new".to_vec());
    registry.invalidate_route_blob("peer", b"old");
    assert_eq!(registry.get_route("peer"), Some(&b"new"[..]));
    registry.invalidate_route_blob("peer", b"new");
    assert_eq!(registry.get_route("peer"), None);
}

/// A dead media route (another blob) leaves the peer's DM route.
#[tokio::test]
async fn a_dead_media_route_leaves_the_dm_route() {
    let mut registry = PeerRegistry::new(900, 3, 30);
    registry.cache_route("peer", b"dm".to_vec());
    assert_eq!(registry.peers_with_blobs(&[b"media".to_vec()]).len(), 0);
    assert_eq!(registry.get_route("peer"), Some(&b"dm"[..]));
}

/// Review finding 6: a send importing the cached route on every lookup is
/// traced once per blob; caching the same blob again keeps that, while a
/// new blob or an evicted import is traced again.
#[tokio::test]
async fn an_import_is_traced_once_per_blob_and_again_after_its_eviction() {
    let mut registry = PeerRegistry::new(900, 3, 30);
    registry.cache_route("peer", b"a".to_vec());
    assert!(registry.first_import("peer", b"a"));
    assert!(
        !registry.first_import("peer", b"a"),
        "a lookup is not an import"
    );
    registry.cache_route("peer", b"a".to_vec());
    assert!(
        !registry.first_import("peer", b"a"),
        "the same blob cached again"
    );
    assert_eq!(
        registry.peers_with_blobs(&[b"a".to_vec()]),
        vec!["peer".to_owned()]
    );
    assert!(
        registry.first_import("peer", b"a"),
        "imported again after its eviction"
    );
    registry.cache_route("peer", b"b".to_vec());
    assert!(registry.first_import("peer", b"b"), "a new blob");
    assert!(registry.first_import("other", b"x"), "a blob not cached");
}
