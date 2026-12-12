//! A send made under a [`StillWanted`] predicate is handed off only while
//! it holds: a fan-out re-resolving a stale route resends nothing once the
//! caller stopped wanting it (a voice join after our leave began, #125),
//! and a broadcast held for want of peers keeps its predicate for the drain.

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

fn flag(wanted: bool) -> (Arc<AtomicBool>, StillWanted) {
    let flag = Arc::new(AtomicBool::new(wanted));
    let read = Arc::clone(&flag);
    (flag, Arc::new(move || read.load(Ordering::SeqCst)))
}

/// Bob's route is stale: the first send fails and the fan-out re-resolves
/// his route, held until released. The resend goes only if still wanted.
async fn resend_after_a_held_resolution(still_wanted_at_release: bool) -> usize {
    let deps = Arc::new(MockDeps::new());
    let hold = Arc::new(tokio::sync::Notify::new());
    {
        let mut st = deps.state.lock();
        st.peers = Some(vec![PeerInfo {
            pseudonym_key: "bob".into(),
            route_blob: vec![9, 9, 9],
        }]);
        st.send_results.push_back(Err("stale".into()));
        st.send_results.push_back(Ok(()));
        st.fresh_routes.insert("bob".into(), vec![7, 7, 7]);
        st.resolve_hold = Some(Arc::clone(&hold));
    }
    let (wanted, still) = flag(true);

    send_to_mesh_raw_while(Arc::clone(&deps), "c1", fake_signed(b"join"), Some(still)).unwrap();
    for _ in 0..200 {
        if deps.state.lock().sent_payloads.len() == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    assert_eq!(
        deps.state.lock().sent_payloads.len(),
        1,
        "the first send went"
    );

    wanted.store(still_wanted_at_release, Ordering::SeqCst);
    hold.notify_one();
    while !deps.scope.is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    let sent = deps.state.lock().sent_payloads.len();
    sent
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fan_out_no_longer_wanted_resends_nothing_after_its_route_resolves() {
    assert_eq!(resend_after_a_held_resolution(false).await, 1, "no resend");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fan_out_still_wanted_resends_over_the_resolved_route() {
    assert_eq!(resend_after_a_held_resolution(true).await, 2, "the resend");
}

/// No longer wanted before the fan-out ran: nothing is handed off at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fan_out_no_longer_wanted_sends_nothing() {
    let deps = Arc::new(MockDeps::new());
    deps.state.lock().peers = Some(vec![PeerInfo {
        pseudonym_key: "bob".into(),
        route_blob: vec![9, 9, 9],
    }]);
    let (_, still) = flag(false);
    send_to_mesh_raw_while(Arc::clone(&deps), "c1", fake_signed(b"join"), Some(still)).unwrap();
    while !deps.scope.is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    assert_eq!(deps.state.lock().sent_payloads.len(), 0);
}

/// Held for want of peers, a broadcast keeps the predicate it was sent
/// under, for the drain to read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_broadcast_keeps_its_predicate() {
    let deps = Arc::new(MockDeps::new());
    deps.state.lock().peers = Some(Vec::new());
    let (wanted, still) = flag(true);
    send_to_mesh_raw_while(Arc::clone(&deps), "c1", fake_signed(b"join"), Some(still)).unwrap();
    send_to_mesh_raw(Arc::clone(&deps), "c1", fake_signed(b"other")).unwrap();

    wanted.store(false, Ordering::SeqCst);
    let st = deps.state.lock();
    assert_eq!(st.pending_queue.len(), 2);
    let kept = st.pending_still[0]
        .as_ref()
        .expect("the join kept its predicate");
    assert!(!kept(), "the drain reads it as it is then");
    assert!(st.pending_still[1].is_none(), "a send with none keeps none");
}
