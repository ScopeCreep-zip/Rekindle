#![cfg(not(loom))]
//! Adversarial and antagonistic tests.
//!
//! These tests simulate misbehaving producers, resource exhaustion,
//! concurrent contention, and edge cases that would surface regressions
//! in a load-bearing production path. `ReorderWindow` is held to a model of
//! itself in `window_arrivals.rs`.

use rekindle_transport_buff::credit::CreditGuard;
use rekindle_transport_buff::dispatch::DispatchQueue;
use rekindle_transport_buff::pool::SlabPool;
use rekindle_transport_buff::traits::{
    ImmediateReturn, NoOpLifecycle, SlotLifecycle, SpinWake,
};
use rekindle_transport_buff::ReorderWindow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// CreditGuard adversarial
// ---------------------------------------------------------------------------

#[test]
fn credit_guard_exact_ceiling_boundary() {
    let guard = CreditGuard::new(100);

    // Reserve exactly at ceiling.
    assert!(guard.try_reserve(100));
    assert!(!guard.try_reserve(1));
    assert_eq!(guard.inflight(), 100);
    assert_eq!(guard.headroom(), 0);

    // Release 1, reserve 1.
    guard.release(1);
    assert!(guard.try_reserve(1));
    assert!(!guard.try_reserve(1));
}

#[test]
fn credit_guard_adversarial_overflow() {
    let guard = CreditGuard::new(u64::MAX);

    // Reserve u64::MAX should succeed (exactly at ceiling).
    assert!(guard.try_reserve(u64::MAX));
    assert!(!guard.try_reserve(1));

    guard.release(u64::MAX);
    assert_eq!(guard.inflight(), 0);
}

#[test]
fn credit_guard_concurrent_exact_admission() {
    // N threads try to reserve 1 byte each against ceiling N.
    // Exactly N must succeed.
    let n = 50usize;
    let guard = Arc::new(CreditGuard::new(n as u64));

    let handles: Vec<_> = (0..n * 2)
        .map(|_| {
            let g = guard.clone();
            std::thread::spawn(move || g.try_reserve(1))
        })
        .collect();

    let successes: usize = handles
        .into_iter()
        .map(|h| h.join().unwrap())
        .filter(|&ok| ok)
        .count();

    assert_eq!(successes, n);
    assert_eq!(guard.inflight(), n as u64);
}

// ---------------------------------------------------------------------------
// SlabPool adversarial
// ---------------------------------------------------------------------------

#[test]
fn pool_exhaust_release_reacquire_cycle() {
    let pool = SlabPool::<u64>::new(4, ImmediateReturn, NoOpLifecycle);

    for _ in 0..100 {
        let guards: Vec<_> = (0..4).map(|_| pool.try_acquire().unwrap()).collect();
        assert!(pool.try_acquire().is_none());
        for g in guards {
            pool.release(g);
        }
        pool.reclaim();
        assert_eq!(pool.available(), 4);
    }
}

#[test]
fn pool_guard_drop_on_panic_returns_slab() {
    let pool = SlabPool::<u64>::new(4, ImmediateReturn, NoOpLifecycle);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = pool.try_acquire().unwrap();
        panic!("simulated worker panic");
    }));
    assert!(result.is_err());

    // Guard was dropped by panic unwind → slab returned to free.
    assert_eq!(pool.available(), 4);
}

#[test]
fn pool_reset_lifecycle_fires_on_every_return() {
    static RESETS: AtomicUsize = AtomicUsize::new(0);

    struct CountReset;
    impl SlotLifecycle<u64> for CountReset {
        fn construct(&self) -> u64 { 0 }
        fn reset(&self, _: &mut u64) {
            RESETS.fetch_add(1, Ordering::Relaxed);
        }
    }

    RESETS.store(0, Ordering::Relaxed);
    let pool = SlabPool::new(2, ImmediateReturn, CountReset);

    for _ in 0..50 {
        let g = pool.try_acquire().unwrap();
        pool.release(g);
        pool.reclaim();
    }
    // 50 releases + 0 drops = 50 resets via release path.
    assert_eq!(RESETS.load(Ordering::Relaxed), 50);

    for _ in 0..50 {
        let _g = pool.try_acquire().unwrap();
        // dropped without release → reset via Drop path
    }
    assert_eq!(RESETS.load(Ordering::Relaxed), 100);
}

// ---------------------------------------------------------------------------
// DispatchQueue adversarial
// ---------------------------------------------------------------------------

#[test]
fn dispatch_full_returns_all_items() {
    let q = DispatchQueue::<u64>::new(4, SpinWake);

    for i in 0..4 {
        q.try_push(i, i * 10).unwrap();
    }

    // All 4 attempts when full return the item.
    for i in 4..8 {
        let err = q.try_push(i, i * 10).unwrap_err();
        assert_eq!(err, (i, i * 10));
    }

    // Queue still has original 4 items.
    let mut popped = Vec::new();
    while let Some(item) = q.pop() {
        popped.push(item);
    }
    assert_eq!(popped, vec![(0, 0), (1, 10), (2, 20), (3, 30)]);
}

// ---------------------------------------------------------------------------
// Cross-primitive: credit + dispatch + reorder (the full recv pipeline shape)
// ---------------------------------------------------------------------------

#[test]
fn recv_pipeline_shape_under_memory_pressure() {
    const CHUNK: usize = 32;
    let guard = CreditGuard::new(256); // low ceiling: 8 chunks
    let queue = DispatchQueue::<Vec<u8>>::new(8, SpinWake);
    let mut window = ReorderWindow::<Vec<u8>>::new(64);
    let mut delivered = Vec::new();

    // Chunk 0 is admitted first and decrypted last, so every chunk admitted
    // after it waits in the window and keeps its credit.
    assert!(guard.try_reserve(CHUNK as u64));
    let mut admitted = 1;
    let mut shed = 0;
    for seq in 1..20u64 {
        if !guard.try_reserve(CHUNK as u64) {
            shed += 1;
            continue;
        }
        admitted += 1;
        queue.try_push(seq, vec![seq as u8; CHUNK]).unwrap();
        let (seq, data) = queue.pop().unwrap();
        assert_eq!(window.accept(seq, data, |_, _| panic!("chunk 0 is missing")), Ok(0));
    }
    assert_eq!((admitted, shed, guard.headroom()), (8, 12, 0));

    window
        .accept(0, vec![0; CHUNK], |seq, data| {
            guard.release(data.len() as u64);
            delivered.push(seq);
        })
        .unwrap();
    assert_eq!(delivered, (0..8).collect::<Vec<_>>());
    assert_eq!(guard.inflight(), 0);
}
