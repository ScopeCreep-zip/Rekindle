use std::sync::Arc;
use std::time::Duration;

use rekindle_records::lease::LeaseId;
use rekindle_records::port::{PortError, RecordPort, RecordSchema, RouteClass, SetOutcome};

use crate::faults::Writes;
use crate::{Fault, Netsim, Node};

pub(crate) enum WriteFault {
    Route(String),
    LoseReply,
    LoseAllReplies,
}

async fn record(node: &Node) -> (Arc<dyn RecordPort>, LeaseId, String) {
    let pool = node.ports.records.start_session().unwrap();
    let (lease, key, _) = pool
        .create(&RecordSchema::Dflt { owner_subkeys: 1 }, None)
        .await
        .unwrap();
    (pool, lease, key)
}

fn stall(sim: &Netsim) {
    sim.fault(Fault::WriteStalls {
        node: 0,
        of: Writes::Subkey {
            subkey: 0,
            record: None,
        },
        stall: Duration::from_secs(3),
    });
}

async fn wait_for_set(sim: &Netsim, key: &str) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !sim.is_setting(0, key, 0) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn write_cover_route_released_during_set() {
    let (sim, nodes) = Netsim::nodes(2, 601);
    let _pump = sim.start();
    let blob = crate::routes_tests::own_blob(&nodes[0]).await;
    let route = crate::routes::route_id(&blob).unwrap();
    let (pool, lease, key) = record(&nodes[0]).await;
    stall(&sim);
    sim.net.inner.lock().nodes[0].write_fault = Some(WriteFault::Route(route.clone()));

    let first = async {
        assert_eq!(
            pool.set(lease, 0, vec![1], None).await.unwrap(),
            SetOutcome::Offline
        );
    };
    let second = async {
        wait_for_set(&sim, &key).await;
        nodes[0].ports.routes.release_own_class(RouteClass::General);
        // Graceful release drains pending replies. Kill the retired route
        // to stage an actual loss while the backend write is in flight.
        sim.fault(Fault::RouteDeath { node: 0 });
        assert!(!sim.net.inner.lock().routes.contains_key(&route));
        // One more attempt takes the stale route and completes the cluster.
        sim.net.inner.lock().nodes[0].write_fault = Some(WriteFault::Route(route));
        let next = pool.set(lease, 0, vec![2], None);
        tokio::pin!(next);
        assert!(tokio::time::timeout(Duration::from_millis(10), &mut next)
            .await
            .is_err());
        assert_eq!(
            sim.app_sets_at(0, &key, 0),
            1,
            "replacement started before route loss settled"
        );
        assert_eq!(next.await.unwrap(), SetOutcome::Offline);
    };
    tokio::join!(first, second);

    let recovery = pool.set(lease, 0, vec![3], None);
    let watch = async {
        let failed_at = tokio::time::Instant::now();
        wait_for_set(&sim, &key).await;
        let elapsed = failed_at.elapsed();
        assert!(
            elapsed > Duration::from_millis(1),
            "clustered failure should delay recovery"
        );
        assert!(
            elapsed <= Duration::from_millis(251),
            "first backoff exceeds its cap"
        );
    };
    let (recovered, ()) = tokio::join!(recovery, watch);
    assert_eq!(recovered.unwrap(), SetOutcome::Landed);
    assert_eq!(
        sim.app_gets_at(0, &key, 0),
        0,
        "known offline misses need no verification read"
    );
    assert_eq!(
        pool.get(lease, 0, true).await.unwrap().unwrap().data,
        vec![3]
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn write_cover_burst_coalesces_to_newest() {
    let (sim, nodes) = Netsim::nodes(2, 602);
    let _pump = sim.start();
    let (pool, lease, key) = record(&nodes[0]).await;
    stall(&sim);
    let first = pool.set(lease, 0, vec![0], None);
    let burst = async {
        wait_for_set(&sim, &key).await;
        let mut writes = (1..50)
            .map(|byte| pool.set(lease, 0, vec![byte], None))
            .collect::<Vec<_>>();
        for write in &mut writes {
            assert!(
                std::future::poll_fn(|cx| std::task::Poll::Ready(
                    write.as_mut().poll(cx).is_pending()
                ))
                .await
            );
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(
            sim.app_sets_at(0, &key, 0),
            1,
            "more than one set entered the backend"
        );
        let mut outcomes = Vec::new();
        for write in writes {
            outcomes.push(write.await);
        }
        outcomes
    };
    let (first, mut outcomes) = tokio::join!(first, burst);
    assert_eq!(first.unwrap(), SetOutcome::Landed);
    assert_eq!(sim.app_sets_at(0, &key, 0), 2);
    assert_eq!(sim.net.inner.lock().nodes[0].peak_record_sets[&key], 1);
    assert_eq!(outcomes.pop(), Some(Ok(SetOutcome::Landed)));
    assert!(outcomes
        .into_iter()
        .all(|outcome| matches!(outcome, Err(PortError::NotStored { subkey: 0, .. }))));
    assert_eq!(
        pool.get(lease, 0, true).await.unwrap().unwrap().data,
        vec![49]
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn write_cover_timeout_landed_without_resend() {
    let (sim, nodes) = Netsim::nodes(2, 603);
    let _pump = sim.start();
    let (pool, lease, key) = record(&nodes[0]).await;
    sim.net.inner.lock().nodes[0].write_fault = Some(WriteFault::LoseReply);

    assert_eq!(
        pool.set(lease, 0, vec![1], None).await.unwrap(),
        SetOutcome::Landed
    );
    assert_eq!(
        sim.app_sets_at(0, &key, 0),
        1,
        "the timed-out set already landed"
    );
    assert_eq!(
        sim.app_gets_at(0, &key, 0),
        1,
        "read before deciding whether to resend"
    );
    assert_eq!(
        pool.get(lease, 0, true).await.unwrap().unwrap().data,
        vec![1]
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn write_cover_durable_reply_loss_exhausts_confirmation_budget() {
    let (sim, nodes) = Netsim::nodes(2, 604);
    let _pump = sim.start();
    crate::tests::until_ready(&sim, 0).await;
    let (pool, lease, key) = record(&nodes[0]).await;
    let mut settled = pool.settled();
    sim.net.inner.lock().nodes[0].write_fault = Some(WriteFault::LoseAllReplies);

    let outcome = pool.set_durable(lease, 0, vec![41], None).await.unwrap();
    assert_eq!(outcome, SetOutcome::Unconfirmed);
    assert_eq!(sim.app_sets_at(0, &key, 0), 4);
    assert_eq!(pool.held_writes(), [(key.clone(), 0)]);

    sim.net.inner.lock().nodes[0].write_fault = None;
    assert_eq!(pool.get(lease, 0, true).await.unwrap().unwrap().data, [41]);
    assert!(settled.recv().await.unwrap().landed);
    assert_eq!(pool.held_writes(), [] as [(String, u32); 0]);
    assert_eq!(sim.app_sets_at(0, &key, 0), 4);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn write_cover_durable_caller_timeout_keeps_the_attempt() {
    let (sim, nodes) = Netsim::nodes(2, 605);
    let _pump = sim.start();
    crate::tests::until_ready(&sim, 0).await;
    let (pool, lease, key) = record(&nodes[0]).await;
    stall(&sim);
    let mut settled = pool.settled();

    assert!(tokio::time::timeout(
        Duration::from_secs(1),
        pool.set_durable(lease, 0, vec![42], None),
    )
    .await
    .is_err());
    assert!(sim.is_setting(0, &key, 0));
    assert_eq!(pool.held_writes(), [(key.clone(), 0)]);
    let retried = pool.set_durable(lease, 0, vec![42], None).await;
    assert_eq!(retried.unwrap(), SetOutcome::Landed);
    assert!(settled.try_recv().unwrap().landed);
    assert_eq!(pool.held_writes(), [] as [(String, u32); 0]);
    assert_eq!(sim.app_sets_at(0, &key, 0), 1);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn write_cover_durable_elapsed_budget_keeps_the_attempt_until_it_settles() {
    let (sim, nodes) = Netsim::nodes(2, 606);
    let _pump = sim.start();
    crate::tests::until_ready(&sim, 0).await;
    let (pool, lease, key) = record(&nodes[0]).await;
    let mut settled = pool.settled();
    sim.fault(Fault::WriteStalls {
        node: 0,
        of: Writes::Record(key.clone()),
        stall: Duration::from_secs(70),
    });

    let start = tokio::time::Instant::now();
    let outcome = pool.set_durable(lease, 0, vec![43], None).await.unwrap();
    assert_eq!(outcome, SetOutcome::Unconfirmed);
    assert_eq!(start.elapsed(), Duration::from_secs(60));
    assert!(sim.is_setting(0, &key, 0));
    assert_eq!(pool.held_writes(), [(key.clone(), 0)]);
    assert!(settled.recv().await.unwrap().landed);
    assert_eq!(pool.held_writes(), [] as [(String, u32); 0]);
    assert_eq!(sim.app_sets_at(0, &key, 0), 1);
    assert_eq!(pool.get(lease, 0, true).await.unwrap().unwrap().data, [43]);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn write_cover_distinct_subkeys_can_overlap() {
    let (sim, nodes) = Netsim::nodes(2, 608);
    let _pump = sim.start();
    let pool = nodes[0].ports.records.start_session().unwrap();
    let (lease, key, _) = pool
        .create(&RecordSchema::Dflt { owner_subkeys: 2 }, None)
        .await
        .unwrap();
    stall(&sim);
    let slow = pool.set(lease, 0, vec![0], None);
    let independent = async {
        wait_for_set(&sim, &key).await;
        assert_eq!(
            pool.set(lease, 1, vec![1], None).await.unwrap(),
            SetOutcome::Landed
        );
        assert!(sim.is_setting(0, &key, 0));
    };
    let (slow, ()) = tokio::join!(slow, independent);
    assert_eq!(slow.unwrap(), SetOutcome::Landed);
}
