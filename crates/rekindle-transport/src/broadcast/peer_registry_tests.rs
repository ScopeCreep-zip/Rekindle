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

/// Defect 154: a blob whose import Veilid evicted is no cache hit until a
/// read of the peer's profile caches it again, so a send reads before it
/// imports; the blob stays held meanwhile (no change of generation), and a
/// newer publication replaces it.
#[tokio::test]
async fn an_evicted_blob_waits_for_a_read_of_the_profile() {
    let mut registry = PeerRegistry::new(900, 3, 30);
    registry.cache_route("peer", b"a".to_vec());
    let generation = registry.route_generation("peer");
    assert_eq!(
        registry.peers_with_blobs(&[b"a".to_vec()]),
        vec!["peer".to_owned()]
    );
    assert_eq!(registry.get_route("peer"), None, "no hit until a read");
    registry.drop_stale_route("peer");
    assert_eq!(
        registry.route_generation("peer"),
        generation,
        "a fresh route awaiting a read is kept"
    );
    registry.cache_route("peer", b"a".to_vec());
    assert_eq!(
        registry.get_route("peer"),
        Some(&b"a"[..]),
        "the read named the same blob"
    );
    assert_eq!(registry.route_generation("peer"), generation);

    registry.peers_with_blobs(&[b"a".to_vec()]);
    registry.cache_route("peer", b"b".to_vec());
    assert_eq!(
        registry.get_route("peer"),
        Some(&b"b"[..]),
        "the read found a newer publication"
    );
}
