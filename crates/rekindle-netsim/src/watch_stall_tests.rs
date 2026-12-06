use std::time::Duration;

use rekindle_records::port::{OpenIntent, PortEvent, RecordSchema};

use crate::{Fault, Netsim};

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn watch_stall_inspect_recovers_dropped_notification() {
    let (sim, mut nodes) = Netsim::nodes(2, 607);
    let _pump = sim.start();
    let writer = nodes[0].ports.records.start_session().unwrap();
    let reader = nodes[1].ports.records.start_session().unwrap();
    let (write, key, _) = writer
        .create(&RecordSchema::Dflt { owner_subkeys: 1 }, None)
        .await
        .unwrap();
    writer.set(write, 0, vec![0], None).await.unwrap();
    let read = reader.acquire(&key, None, OpenIntent::Hold).await.unwrap();
    assert_eq!(reader.get(read, 0, true).await.unwrap().unwrap().seq, 0);
    // Stall the backend watch catch-up too, so only the pool can recover.
    sim.net.inner.lock().nodes[1].stall_watch_catchup = true;
    sim.fault(Fault::DropValueChanges {
        node: 1,
        key: key.clone(),
        drop: true,
    });
    reader.watch(read, &[0]).await.unwrap();
    writer.set(write, 0, vec![1], None).await.unwrap();

    let receive = async {
        while let Some(event) = nodes[1].events.recv().await {
            if let PortEvent::ValueChange(change) = event {
                if change.key == key && change.value.is_some() {
                    return change;
                }
            }
        }
        panic!("event stream closed");
    };
    let change = tokio::time::timeout(Duration::from_secs(320), receive)
        .await
        .expect("silence check detected the missed update");
    let value = change.value.unwrap();
    assert_eq!((value.seq, value.data), (1, vec![1]));
    assert_eq!(sim.app_network_inspects(1, &key), 1);
}
