use std::sync::Arc;
use std::time::Duration;

use rekindle_records::lease::LeaseId;
use rekindle_records::port::{PortError, RecordPort, RecordSchema, RouteClass, SetOutcome};

use crate::faults::Writes;
use crate::{Fault, Netsim, Node};

pub(crate) enum WriteFault {
    Route(String),
    LoseReply,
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
