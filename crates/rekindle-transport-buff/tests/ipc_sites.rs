#![cfg(not(loom))]
//! Six IPC call-site shape tests.
//!
//! Proves that rekindle-transport-buff's primitives can express every
//! buffer/reorder/pool/credit pattern used at the six sites in
//! rekindle-transport-ipc, without depending on any IPC-specific type.
//!
//! Each test instantiates the primitive shape the IPC site requires
//! and exercises the lifecycle that site follows. This is the proof
//! the extraction covers every site enumerated in RTB-SPEC-001 Part 1.

use rekindle_transport_buff::pool::SlabPool;
use rekindle_transport_buff::credit::CreditGuard;
use rekindle_transport_buff::dispatch::DispatchQueue;
use rekindle_transport_buff::ReorderWindow;
use rekindle_transport_buff::traits::{
    ImmediateReturn, NoOpLifecycle, SpinWake,
};

// ---------------------------------------------------------------------------
// Site 1 — Send disassembly staging (SlabPool → DispatchQueue)
// ---------------------------------------------------------------------------

#[test]
fn site1_send_disassembly_staging() {
    // Acquire a slab from the pool, write chunk data, push to dispatch queue.
    let pool = SlabPool::<Vec<u8>>::new(8, ImmediateReturn, NoOpLifecycle);
    let queue = DispatchQueue::<Vec<u8>>::new(16, SpinWake);

    for seq in 0..8u64 {
        let mut guard = pool.try_acquire().unwrap();
        // Simulate writing chunk data.
        guard.extend_from_slice(&seq.to_le_bytes());
        let data = guard.clone();
        pool.release(guard);
        pool.reclaim();

        queue.try_push(seq, data).unwrap();
    }

    // Workers consume.
    for expected_seq in 0..8u64 {
        let (seq, data) = queue.pop().unwrap();
        assert_eq!(seq, expected_seq);
        let val = u64::from_le_bytes(data[..8].try_into().unwrap());
        assert_eq!(val, expected_seq);
    }
    assert!(queue.pop().is_none());
}

// ---------------------------------------------------------------------------
// Site 2 — Send crypto-dispatch queue (DispatchQueue, bounded MPMC)
// ---------------------------------------------------------------------------

#[test]
fn site2_send_crypto_dispatch() {
    // Bounded MPMC queue from control loop to rayon encrypt pool.
    let queue = DispatchQueue::<(u64, Vec<u8>)>::new(64, SpinWake);

    // Simulate: control loop pushes seal jobs.
    for i in 0..64u64 {
        let nonce = i; // assigned before dispatch (invariant 4)
        let plaintext = vec![i as u8; 32];
        queue.try_push(i, (nonce, plaintext)).unwrap();
    }

    // Simulate: workers pop and "seal".
    let mut sealed = Vec::new();
    while let Some((seq, (nonce, data))) = queue.pop() {
        // In production: cipher.seal_in_place(&nonce, &aad, &mut data)
        sealed.push((seq, nonce, data.len()));
    }

    assert_eq!(sealed.len(), 64);
    // Workers may pop in any order — but all items are consumed.
    assert!(queue.is_empty());
}

// ---------------------------------------------------------------------------
// Sites 3 and 5 — Reorder after crypto, sending and receiving
//                 (DispatchQueue → workers → ReorderWindow, one owner)
// ---------------------------------------------------------------------------

#[test]
fn sites3_and_5_reorder_after_crypto() {
    // Workers finish in any order and hand their output to one task over a
    // queue; that task delivers it in sequence.
    let work = DispatchQueue::<Vec<u8>>::new(128, SpinWake);
    let done = DispatchQueue::<Vec<u8>>::new(128, SpinWake);
    for seq in 0..128u64 {
        work.try_push(seq, vec![seq as u8; 32]).unwrap();
    }
    std::thread::scope(|workers| {
        for _ in 0..4 {
            workers.spawn(|| {
                while let Some((seq, data)) = work.pop() {
                    done.try_push(seq, data).unwrap();
                }
            });
        }
    });

    let mut window = ReorderWindow::<Vec<u8>>::new(256);
    let mut delivered = Vec::new();
    while let Some((seq, data)) = done.pop() {
        window
            .accept(seq, data, |seq, data| {
                assert_eq!(data[0], seq as u8);
                delivered.push(seq);
            })
            .unwrap();
    }
    assert_eq!(delivered, (0..128).collect::<Vec<_>>());
}

// ---------------------------------------------------------------------------
// Site 4 — Receive decrypt-dispatch queue (DispatchQueue, bounded MPMC)
// ---------------------------------------------------------------------------

#[test]
fn site4_recv_decrypt_dispatch() {
    // Same shape as site 2 but for inbound ciphertext → rayon decrypt pool.
    // The bound here interacts with CreditGuard (site 6).
    let guard = CreditGuard::new(1024);
    let queue = DispatchQueue::<Vec<u8>>::new(16, SpinWake);

    for i in 0..16u64 {
        let chunk_len = 64u64;
        // Reserve memory first.
        assert!(guard.try_reserve(chunk_len));
        // Then dispatch to decrypt pool.
        let ciphertext = vec![i as u8; chunk_len as usize];
        queue.try_push(i, ciphertext).unwrap();
    }

    // Workers decrypt.
    while let Some((seq, data)) = queue.pop() {
        assert_eq!(data.len(), 64);
        // On delivery: release credit.
        guard.release(64);
        let _ = seq;
    }

    assert_eq!(guard.inflight(), 0);
}

// ---------------------------------------------------------------------------
// Site 6 — Send FixedBuf pool + recv GlobalMemoryGuard
//           (SlabPool with ReturnGate + CreditGuard)
// ---------------------------------------------------------------------------

#[test]
fn site6_send_pool_closed_loop() {
    // Closed-loop: send pool bounds memory by slab count.
    let pool = SlabPool::<Vec<u8>>::new(4, ImmediateReturn, NoOpLifecycle);

    // Exhaust all 4 slabs.
    let guards: Vec<_> = (0..4)
        .map(|_| pool.try_acquire().unwrap())
        .collect();
    // Pool exhausted — backpressure.
    assert!(pool.try_acquire().is_none());

    // Release and reclaim.
    for g in guards {
        pool.release(g);
    }
    pool.reclaim();
    assert_eq!(pool.available(), 4);
}

#[test]
fn site6_recv_credit_guard_open_loop() {
    // Open-loop: credit guard bounds recv memory by byte ceiling.
    let guard = CreditGuard::new(1024);

    // Admit chunks until ceiling.
    assert!(guard.try_reserve(512));
    assert!(guard.try_reserve(512));
    // At ceiling — shed.
    assert!(!guard.try_reserve(1));

    // Deliver → release.
    guard.release(512);
    assert_eq!(guard.headroom(), 512);

    // Can admit again.
    assert!(guard.try_reserve(512));
    guard.release(1024);
    assert_eq!(guard.inflight(), 0);
}
