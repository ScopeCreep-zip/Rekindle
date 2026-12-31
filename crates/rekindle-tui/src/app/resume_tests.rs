//! Terminal ownership changes wake an otherwise idle application.

use std::rc::Rc;

use super::{Driver, LIMIT};

#[tokio::test]
async fn a_resume_wakes_the_locked_client_without_a_key_or_host_event() {
    let mut client = Driver::start(false).await;
    client
        .until("the locked client", |screen| screen.contains("Passphrase:"))
        .await;
    let shown = Rc::clone(&client.shown);
    shown.resume_pending.set(true);
    shown.woke.notify_one();
    let reported = tokio::time::timeout(LIMIT, async {
        while shown.resume_reports.get() == 0 {
            shown.changed.notified().await;
        }
    });
    client
        .during(reported)
        .await
        .expect("resume reports without input");
    assert_eq!(shown.resume_reports.get(), 1);
}
