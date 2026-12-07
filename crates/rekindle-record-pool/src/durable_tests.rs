use super::*;

#[test]
fn backoff_doubles_from_two_seconds_to_a_minute() {
    assert_eq!(backoff(0), Duration::from_secs(2));
    assert_eq!(backoff(1), Duration::from_secs(4));
    assert_eq!(backoff(4), Duration::from_secs(32));
    assert_eq!(backoff(5), Duration::from_secs(60));
    assert_eq!(backoff(30), Duration::from_secs(60));
}

#[tokio::test(start_paused = true)]
async fn one_time_writer_is_released_after_its_held_write_settles() {
    use crate::test_support::{pool_on, MemDht};

    let backend = Arc::new(MemDht::default());
    let pool = pool_on(Arc::clone(&backend));
    let (lease, key, owner) = pool
        .create(rekindle_records::schema::single(), None)
        .await
        .unwrap();
    let mut settled = pool.settled();
    backend.offline(true);
    let (written, ()) = tokio::join!(pool.set_and_wait(lease, 0, vec![1], None, false), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(pool.held_writes(), vec![(key.clone(), 0)]);
        assert_eq!(pool.key_of(lease).as_deref(), Some(key.as_str()));
        backend.offline(false);
    });
    assert_eq!(written.unwrap(), SetOutcome::Landed);
    assert_eq!(
        settled.try_recv().unwrap(),
        Settled {
            record_key: key.clone(),
            subkey: 0,
            landed: true
        }
    );
    assert_eq!(pool.held_writes(), [] as [(String, u32); 0]);
    assert_eq!(pool.republishing(), [] as [(String, u32); 0]);
    pool.release(lease).await;
    drop(owner);
    assert!(pool.key_of(lease).is_none());
    assert_eq!(backend.value(&key, 0).unwrap().data, vec![1]);
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_held_one_time_write_retires_its_payload() {
    use crate::test_support::{pool_on, MemDht};

    let backend = Arc::new(MemDht::default());
    let pool = pool_on(Arc::clone(&backend));
    let (lease, key, owner) = pool
        .create(rekindle_records::schema::single(), None)
        .await
        .unwrap();
    backend.offline(true);
    assert!(tokio::time::timeout(
        Duration::from_secs(1),
        pool.set_and_wait(lease, 0, vec![1], None, false),
    )
    .await
    .is_err());
    assert_eq!(backend.sets(), 1);
    assert_eq!(pool.held_writes(), [] as [(String, u32); 0]);
    assert_eq!(pool.take_held(), [] as [UnsentWrite; 0]);
    pool.release(lease).await;
    drop(owner);
    backend.offline(false);
    tokio::time::sleep(REPUSH_MAX).await;
    assert_eq!(backend.sets(), 1);
    assert!(backend.value(&key, 0).is_none());
}

/// A held write that leaves the pool without landing is settled `landed:
/// false`: a waiter on the pool's held writes (the own-records stage's
/// `landed`, the prekey head's `head_landed`) wakes on `settled` alone, and
/// would otherwise wait for an unrelated record to settle.
#[tokio::test(start_paused = true)]
async fn a_held_write_whose_wait_is_dropped_is_settled_not_landed() {
    use crate::test_support::{pool_on, MemDht};

    let backend = Arc::new(MemDht::default());
    let pool = pool_on(Arc::clone(&backend));
    let (lease, key, _owner) = pool
        .create(rekindle_records::schema::single(), None)
        .await
        .unwrap();
    let mut settled = pool.settled();
    backend.offline(true);
    assert!(tokio::time::timeout(
        Duration::from_secs(1),
        pool.set_and_wait(lease, 0, vec![1], None, false),
    )
    .await
    .is_err());
    assert_eq!(pool.held_writes(), [] as [(String, u32); 0]);
    assert_eq!(
        settled.try_recv().expect("the dropped write is settled"),
        Settled {
            record_key: key,
            subkey: 0,
            landed: false
        }
    );
}
