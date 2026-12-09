//! Attachment, readiness and the messages of a detached node (plan E2.B S9)
//! against Veilid.

use std::time::Duration;

use rekindle_records::port::{
    PeerTarget, PortError, PortEvent, RecordSchema, RouteClass, SetOutcome,
};
use rekindle_types::config::SafetyProfile;

use super::tests::{attached, recv};
use super::*;

/// The attachment updates `node` hears until one reaches `last`.
async fn states_until(node: &mut Node, last: &str) -> Vec<(String, bool, bool)> {
    let mut seen = Vec::new();
    loop {
        if let PortEvent::Attachment {
            state,
            is_attached,
            public_internet_ready,
            ..
        } = recv(node).await
        {
            let done = state == last;
            seen.push((state, is_attached, public_internet_ready));
            if done {
                return seen;
            }
        }
    }
}

fn ready(sim: &Netsim, node: usize) -> bool {
    sim.net.inner.lock().nodes[node].ready.get()
}

/// Node 1's general route, imported at node 0.
async fn route_to_1(sim: &Netsim, nodes: &mut [Node]) -> PeerTarget {
    nodes[1].ports.routes.want_own();
    let blob = nodes[1]
        .ports
        .routes
        .available_own(RouteClass::General)
        .await;
    attached(&mut nodes[0]).await;
    attached(&mut nodes[1]).await;
    sim.quiesce().await;
    nodes[0].ports.routes.import(&blob).unwrap()
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn attachment_steps_through_veilid_s_states() {
    let (sim, mut nodes) = Netsim::nodes(1, 21);
    let _pump = sim.start();
    let names = |seen: &[(String, bool, bool)]| -> Vec<String> {
        seen.iter().map(|s| s.0.clone()).collect()
    };
    let up = states_until(&mut nodes[0], "attached_full").await;
    assert_eq!(
        names(&up),
        [
            "attaching",
            "attached_weak",
            "attached_fair",
            "attached_good",
            "attached_strong",
            "attached_full"
        ]
    );
    // `is_attached` from AttachedWeak (Veilid 0.5.8 `veilid_state.rs:31-41`).
    assert!(!up[0].1);
    assert!(up[1..].iter().all(|s| s.1));
    assert!(ready(&sim, 0));
    sim.fault(Fault::Detach {
        node: 0,
        detached: true,
    });
    let down = states_until(&mut nodes[0], "detached").await;
    assert_eq!(names(&down), ["detaching", "detached"]);
    assert!(down.iter().all(|s| !s.1 && !s.2));
    assert!(!ready(&sim, 0));
    sim.fault(Fault::Detach {
        node: 0,
        detached: false,
    });
    let back = states_until(&mut nodes[0], "attached_good").await;
    assert_eq!(back.first().map(|s| s.0.as_str()), Some("attaching"));
    assert!(ready(&sim, 0));
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_detached_node_neither_sends_nor_receives() {
    let (sim, mut nodes) = Netsim::nodes(2, 22);
    let _pump = sim.start();
    let target = route_to_1(&sim, &mut nodes).await;
    let profile = SafetyProfile::default_dht();
    // In flight when the receiver detaches: lost.
    let messages = nodes[0].ports.messages.clone();
    messages.send(&target, &profile, vec![1]).await.unwrap();
    sim.fault(Fault::Detach {
        node: 1,
        detached: true,
    });
    // Sent to a detached node: dispatched, then lost; a call times out.
    messages.send(&target, &profile, vec![2]).await.unwrap();
    let started = tokio::time::Instant::now();
    assert!(matches!(
        messages.call(&target, &profile, vec![3]).await,
        Err(PortError::Timeout(_))
    ));
    assert!(started.elapsed() >= call_timeout());
    sim.quiesce().await;
    while let Ok(event) = nodes[1].events.try_recv() {
        assert!(
            matches!(event, PortEvent::Attachment { .. }),
            "a detached node got {event:?}"
        );
    }
    // A detached sender: its RPC processor is down (`TryAgain`).
    sim.fault(Fault::Detach {
        node: 0,
        detached: true,
    });
    assert!(matches!(
        messages.send(&target, &profile, vec![4]).await,
        Err(PortError::Unreachable(_))
    ));
    assert!(matches!(
        messages.call(&target, &profile, vec![5]).await,
        Err(PortError::Unreachable(_))
    ));
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_internet_ready_flap_gates_the_dht_while_attached() {
    let (sim, mut nodes) = Netsim::nodes(1, 23);
    let _pump = sim.start();
    attached(&mut nodes[0]).await;
    let pool = nodes[0].ports.records.start_session().unwrap();
    let mut settled = pool.settled();
    let (lease, key, _) = pool
        .create(&RecordSchema::Dflt { owner_subkeys: 1 }, None)
        .await
        .unwrap();
    sim.fault(Fault::InternetReady {
        node: 0,
        ready: false,
    });
    let PortEvent::Attachment {
        state,
        is_attached,
        public_internet_ready,
        ..
    } = recv(&mut nodes[0]).await
    else {
        panic!("expected an attachment update");
    };
    assert_eq!(
        (state.as_str(), is_attached, public_internet_ready),
        ("attached_full", true, false)
    );
    assert!(!ready(&sim, 0));
    assert_eq!(
        pool.set_durable(lease, 0, b"flap".to_vec(), None)
            .await
            .unwrap(),
        SetOutcome::Offline
    );
    // Back within the flap: the pool's re-push lands the held write.
    sim.fault(Fault::InternetReady {
        node: 0,
        ready: true,
    });
    let landed = tokio::time::timeout(Duration::from_secs(120), settled.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(landed.landed && ready(&sim, 0));
    assert_eq!(sim.network_get(&key, 0).unwrap().data, b"flap");
}

/// A stall of 2.5 s or more re-sends the unchanged attachment state
/// (Veilid 0.5.8 `attachment_manager/mod.rs:557-581`, `:1036-1043`); a
/// shorter one sends nothing.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_stall_re_sends_the_unchanged_attachment() {
    let (sim, mut nodes) = Netsim::nodes(1, 24);
    let _pump = sim.start();
    attached(&mut nodes[0]).await;
    sim.quiesce().await;
    sim.fault(Fault::Stall { node: 0, ms: 2_499 });
    sim.quiesce().await;
    assert!(
        nodes[0].events.try_recv().is_err(),
        "under 2.5 s, no resend"
    );
    sim.fault(Fault::Stall { node: 0, ms: 2_500 });
    let PortEvent::Attachment {
        state,
        is_attached,
        public_internet_ready,
        ..
    } = recv(&mut nodes[0]).await
    else {
        panic!("expected an attachment update");
    };
    assert_eq!(
        (state.as_str(), is_attached, public_internet_ready),
        ("attached_full", true, true)
    );
    assert!(ready(&sim, 0));
}

/// A public internet that turns ready again is ready one round trip later
/// (Veilid 0.5.8 `online_detector.rs:1337-1352`): the DHT keeps answering
/// "try again" and the ready update arrives then.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn readiness_returns_after_a_round_trip() {
    let (sim, mut nodes) = Netsim::nodes(1, 25);
    let _pump = sim.start();
    attached(&mut nodes[0]).await;
    sim.fault(Fault::InternetReady {
        node: 0,
        ready: false,
    });
    sim.quiesce().await;
    while nodes[0].events.try_recv().is_ok() {}
    sim.fault(Fault::InternetReady {
        node: 0,
        ready: true,
    });
    let not_ready = |sim: &Netsim| sim.net.inner.lock().faults.not_ready.contains(&0);
    tokio::time::sleep(crate::attach::READY_ROUND_TRIP.saturating_sub(Duration::from_millis(100)))
        .await;
    assert!(
        not_ready(&sim) && !ready(&sim, 0),
        "not before the round trip"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!not_ready(&sim) && ready(&sim, 0), "ready after it");
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_reply_to_an_expired_call_is_ignored() {
    let (sim, mut nodes) = Netsim::nodes(2, 24);
    let _pump = sim.start();
    let target = route_to_1(&sim, &mut nodes).await;
    let profile = SafetyProfile::default_dht();
    let (us, them) = nodes.split_at_mut(1);
    let caller = us[0].ports.messages.call(&target, &profile, vec![1]);
    let callee = async {
        loop {
            if let PortEvent::AppCall { call_id, .. } = recv(&mut them[0]).await {
                return call_id;
            }
        }
    };
    let (answer, call_id) = tokio::join!(caller, callee);
    assert!(answer.is_err(), "nobody answered in time");
    assert!(matches!(
        nodes[1].ports.messages.reply(call_id, vec![2]).await,
        Err(PortError::Send(_))
    ));
}

/// A stall's re-sent attachment wakes no readiness waiter, so a held write
/// keeps its backoff: the ready watch moves only on a changed readiness, as
/// `rekindle-transport` `SharedState::set_attachment` sends it (plan VU4,
/// synthesis #6), and the pool's durable repush (`durable.rs`) wakes on it.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_stall_wakes_no_held_write() {
    let (sim, mut nodes) = Netsim::nodes(1, 26);
    let _pump = sim.start();
    attached(&mut nodes[0]).await;
    sim.quiesce().await;
    let pool = nodes[0].ports.records.start_session().unwrap();
    let (lease, key, _) = pool
        .create(&RecordSchema::Dflt { owner_subkeys: 1 }, None)
        .await
        .unwrap();
    sim.fault(Fault::WriteFails {
        node: 0,
        of: Writes::Record(key),
    });
    let _ = pool.set_durable(lease, 0, b"held".to_vec(), None).await;
    sim.quiesce().await;
    let ready_rx = sim.net.inner.lock().nodes[0].ready.subscribe();
    let sets = sim.app_sets(0);
    assert!(sets >= 1, "the app's set is counted");
    for _ in 0..3 {
        sim.fault(Fault::Stall { node: 0, ms: 3_000 });
        let _ = recv(&mut nodes[0]).await;
        sim.quiesce().await;
    }
    assert!(!ready_rx.has_changed().unwrap(), "no readiness edge");
    assert_eq!(sim.app_sets(0), sets, "no re-push burst per stall");
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn retired_route_answers_drain() {
    let (sim, mut nodes) = Netsim::nodes(2, 125);
    let _pump = sim.start();
    let target = route_to_1(&sim, &mut nodes).await;
    let (caller, callee) = nodes.split_at_mut(1);
    let respond = async {
        loop {
            if let PortEvent::AppCall { call_id, .. } = recv(&mut callee[0]).await {
                let routes = &callee[0].ports.routes;
                routes.replace_own_class(RouteClass::General);
                let replacement = routes.available_own(RouteClass::General).await;
                routes.release_retired_own(RouteClass::General, &replacement);
                assert!(sim.net.inner.lock().routes.contains_key(target.as_str()));
                callee[0]
                    .ports
                    .messages
                    .reply(call_id, vec![2])
                    .await
                    .unwrap();
                break;
            }
        }
    };
    let profile = SafetyProfile::default_rpc();
    let (answer, ()) = tokio::join!(
        caller[0].ports.messages.call(&target, &profile, vec![1]),
        respond
    );
    assert_eq!(answer.unwrap(), [2]);
    tokio::time::sleep(rekindle_types::config::RETIRED_ROUTE_DRAIN).await;
    sim.quiesce().await;
    assert!(!sim.net.inner.lock().routes.contains_key(target.as_str()));
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn explicitly_released_route_answers_drain() {
    let (sim, mut nodes) = Netsim::nodes(2, 126);
    let _pump = sim.start();
    let target = route_to_1(&sim, &mut nodes).await;
    let (caller, callee) = nodes.split_at_mut(1);
    assert_reply_survives_retirement(&sim, &caller[0], &mut callee[0], &target, |callee| {
        callee.ports.routes.release_own_class(RouteClass::General);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn relay_replacement_answers_drain_after_ack() {
    use rekindle_route::budget::RouteBudget;

    let (sim, mut nodes) = Netsim::nodes(2, 127);
    let _pump = sim.start();
    attached(&mut nodes[0]).await;
    attached(&mut nodes[1]).await;
    let owner = OwnRoutes::new(
        FakeAllocator::new(1, Arc::clone(&sim.net)),
        sim.net.inner.lock().nodes[1].ready.follower(),
        Arc::new(|| 1),
    );
    owner.attach_budget(
        RouteBudget::seeded(2, 1).state(),
        Arc::new(|| 1),
        Arc::new(|_| {}),
    );
    let session = rekindle_lifecycle::SessionScope::new("relay test", Arc::new(|_| {}));
    let (old, blob) = owner.allocate_relay(&session).await.unwrap();
    let replacement = owner.allocate_relay(&session).await.unwrap();
    let target = nodes[0].ports.routes.import(&blob).unwrap();
    let (caller, callee) = nodes.split_at_mut(1);
    assert_reply_survives_retirement(&sim, &caller[0], &mut callee[0], &target, |_| {
        // The peer has acknowledged the replacement. The old route still owes a reply.
        owner.retire_relay(old);
    })
    .await;
    assert!(sim.net.inner.lock().routes.contains_key(&replacement.0));
}

async fn assert_reply_survives_retirement(
    sim: &Netsim,
    caller: &Node,
    callee: &mut Node,
    target: &PeerTarget,
    retire: impl FnOnce(&Node),
) {
    let respond = async {
        loop {
            if let PortEvent::AppCall { call_id, .. } = recv(callee).await {
                retire(callee);
                callee.ports.messages.reply(call_id, vec![2]).await.unwrap();
                break;
            }
        }
    };
    let profile = SafetyProfile::default_rpc();
    let (answer, ()) = tokio::join!(
        caller.ports.messages.call(target, &profile, vec![1]),
        respond
    );
    assert_eq!(answer.expect("pending reply survives retirement"), [2]);
    tokio::time::sleep(rekindle_types::config::RETIRED_ROUTE_DRAIN).await;
    sim.quiesce().await;
    assert!(!sim.net.inner.lock().routes.contains_key(target.as_str()));
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn receive_routes_never_carry_sends() {
    use crate::network::RouteEntry;
    use crate::routes::RouteOrdering;
    use rekindle_types::config::{RECEIVE_ROUTE_HOP_COUNT, SAFETY_ROUTE_HOP_COUNT};

    let (sim, mut nodes) = Netsim::nodes(2, 126);
    let _pump = sim.start();
    route_to_1(&sim, &mut nodes).await;
    nodes[0].ports.routes.want_own();
    for class in [RouteClass::General, RouteClass::Media] {
        nodes[0].ports.routes.available_own(class).await;
    }
    sim.net.inner.lock().routes.insert(
        "relay-offer".into(),
        RouteEntry {
            node: 0,
            ordering: RouteOrdering::Ordered,
            hops: RECEIVE_ROUTE_HOP_COUNT,
            published: true,
        },
    );
    sim.fault(Fault::PeerInfoChanged { node: 0 });

    for i in 0..1_000 {
        let profile = if i % 2 == 0 {
            SafetyProfile::default_text()
        } else {
            SafetyProfile::default_voice()
        };
        sim.net.select_safety(0, &profile);
        sim.net.select_pool_reply(0, &profile);
    }
    assert!(!sim
        .trace()
        .of(0)
        .any(|e| e.starts_with("manual route selected")));
    // A manual route at the safety depth would be selected after this
    // event, even though Veilid treats it as a receive route.
    sim.net
        .inner
        .lock()
        .routes
        .get_mut("relay-offer")
        .unwrap()
        .hops = SAFETY_ROUTE_HOP_COUNT;
    sim.net.select_safety(0, &SafetyProfile::default_text());
    assert!(sim
        .trace()
        .of(0)
        .any(|e| e == "manual route selected for safety: relay-offer"));
}
