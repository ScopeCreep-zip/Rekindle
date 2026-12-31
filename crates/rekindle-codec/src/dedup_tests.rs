use super::*;

#[test]
fn dedup_cache_rejects_duplicates() {
    let mut cache = DedupCache::new(10);
    assert!(!cache.check_and_insert("c1", "sender1", "msg1", std::time::Instant::now()));
    assert!(cache.check_and_insert("c1", "sender1", "msg1", std::time::Instant::now()));
}

#[test]
fn dedup_cache_different_keys_accepted() {
    let mut cache = DedupCache::new(10);
    assert!(!cache.check_and_insert("c1", "s1", "msg1", std::time::Instant::now()));
    assert!(!cache.check_and_insert("c1", "s1", "msg2", std::time::Instant::now()));
    assert!(!cache.check_and_insert("c1", "s2", "msg1", std::time::Instant::now()));
    assert!(!cache.check_and_insert("c2", "s1", "msg1", std::time::Instant::now()));
}

#[test]
fn dedup_cache_evicts_oldest_at_capacity() {
    let mut cache = DedupCache::new(3);
    cache.check_and_insert("c", "s", "a", std::time::Instant::now());
    cache.check_and_insert("c", "s", "b", std::time::Instant::now());
    cache.check_and_insert("c", "s", "c", std::time::Instant::now());
    assert_eq!(cache.len(), 3);

    // Insert 4th — should evict "a"
    cache.check_and_insert("c", "s", "d", std::time::Instant::now());
    assert_eq!(cache.len(), 3);
    // "a" should no longer be recognized as duplicate
    assert!(!cache.check_and_insert("c", "s", "a", std::time::Instant::now()));
}

#[test]
fn dedup_cache_clear() {
    let mut cache = DedupCache::new(10);
    cache.check_and_insert("c", "s", "msg", std::time::Instant::now());
    cache.clear();
    assert_eq!(cache.len(), 0);
    // Previously seen message is now new
    assert!(!cache.check_and_insert("c", "s", "msg", std::time::Instant::now()));
}

/// An id is a duplicate for [`SEEN_FOR`] after it was first seen, however
/// often it comes again, and new once that has passed.
#[test]
fn an_id_is_remembered_for_its_time_and_no_longer() {
    let mut cache = DedupCache::new(10);
    let first = Instant::now();
    assert!(!cache.check_and_insert("c", "s", "msg", first));
    let late = (first + SEEN_FOR)
        .checked_sub(Duration::from_millis(1))
        .expect("a millisecond before the lapse");
    assert!(cache.check_and_insert("c", "s", "msg", late));
    // The late copy did not renew it.
    assert!(!cache.check_and_insert("c", "s", "msg", first + SEEN_FOR));
    assert_eq!(cache.len(), 1);
}

fn signed(message_id: [u8; 16], payload: &[u8]) -> SignedEnvelope {
    SignedEnvelope {
        community_id: "c".into(),
        sender_pseudonym: "aabb".into(),
        message_id,
        envelope_bytes: payload.to_vec(),
        signature: vec![0; 64],
        ttl: 5,
    }
}

/// One message relayed twice is one key; the same bytes re-sent
/// under a new id are a new key (the roster reconcile's re-send).
#[test]
fn dedup_key_follows_the_message_id_not_the_content() {
    let first = signed([1; 16], b"join");
    let mut relayed = first.clone();
    relayed.ttl -= 1;
    let resent = signed([2; 16], b"join");
    assert_eq!(message_dedup_key(&first), message_dedup_key(&relayed));
    assert_ne!(message_dedup_key(&first), message_dedup_key(&resent));
    assert_eq!(message_dedup_key(&first).len(), 32);
}
