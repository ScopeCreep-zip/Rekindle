//! Defect 175 (#138 pair run 2): a row whose hint never left is owed its
//! hint. A route install brings it forward whether it is still landing or
//! has landed, its landing keeps that, and only a hint that leaves clears
//! it.

use std::time::Duration;

use tokio::sync::Notify;

use super::*;

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap()
}

fn waiting(o: &Outbox<Fake>, id: &str) -> bool {
    o.deps().store.lock().hint_waiting.contains(id)
}

fn next_at(o: &Outbox<Fake>, id: &str) -> i64 {
    let s = o.deps().store.lock();
    s.rows.iter().find(|r| r.client_id == id).unwrap().next_at
}

fn now(o: &Outbox<Fake>) -> i64 {
    o.deps().clock.0.load(Ordering::SeqCst)
}

async fn settle_tasks() {
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
}

/// The run-2 order: the hint is held, the append is in flight, the route
/// is re-admitted (bring forward), then the append lands. The landing keeps
/// the brought-forward time rather than writing the first re-ask, so the
/// next pass re-hints the row at once; the hint leaving clears the wait.
#[tokio::test]
async fn a_landing_keeps_the_bring_forward_of_a_row_whose_hint_is_owed() {
    let o = outbox();
    let hold = Arc::new(Notify::new());
    o.deps().store.lock().hold = Some(Arc::clone(&hold));
    o.enqueue(entry(StreamKind::Dm, "bob", "a"), ())
        .await
        .unwrap();
    script(&o, [AttemptOutcome::AppendingNoHint(b"f".to_vec())]);
    let body = async {
        o.pump().await.unwrap();
        settle_tasks().await;
        assert!(waiting(&o, "a"), "the held hint is owed");
        assert_eq!(state_of(&o, "a"), Some(SendState::Queued), "still landing");
        advance(&o, 500);
        assert_eq!(o.bring_forward(StreamKind::Dm, "bob").await.unwrap(), 1);
        assert_eq!(next_at(&o, "a"), now(&o), "brought forward while landing");
        hold.notify_one();
        settle_tasks().await;
        assert_eq!(state_of(&o, "a"), Some(SendState::Sent), "landed");
        assert_eq!(
            next_at(&o, "a"),
            now(&o),
            "the landing kept the bring-forward, not the first re-ask"
        );
        script(&o, [AttemptOutcome::Sent]);
        o.pump().await.unwrap();
        assert_eq!(
            o.deps().store.lock().attempted.len(),
            2,
            "re-hinted at once"
        );
        assert!(!waiting(&o, "a"), "a hint that left clears the wait");
        assert!(next_at(&o, "a") > now(&o), "then it waits for its re-ask");
    };
    tokio::select! {
        () = o.append_loop() => unreachable!("the appender runs until its scope ends"),
        () = body => {}
    }
}

/// A landed row's re-ask whose hint did not leave stays `sent` and owed;
/// a route install brings it forward (a landed row whose hint left is
/// not), and a re-hint that leaves clears it.
#[tokio::test]
async fn a_landed_rows_unsent_rehint_is_brought_forward_until_one_leaves() {
    let o = outbox();
    o.enqueue(entry(StreamKind::Dm, "bob", "a"), ())
        .await
        .unwrap();
    script(&o, [AttemptOutcome::Appending(b"f".to_vec())]);
    let body = async {
        o.pump().await.unwrap();
        settle_tasks().await;
        assert_eq!(state_of(&o, "a"), Some(SendState::Sent));
        assert!(!waiting(&o, "a"));
        assert_eq!(
            o.bring_forward(StreamKind::Dm, "bob").await.unwrap(),
            0,
            "a landed row whose hint left keeps its re-ask"
        );
        advance(&o, ms(DM_FIRST_REASK) * 2);
        script(&o, [AttemptOutcome::SentNoHint]);
        o.pump().await.unwrap();
        assert_eq!(state_of(&o, "a"), Some(SendState::Sent), "never lowered");
        assert!(waiting(&o, "a"), "the re-hint did not leave");
        assert!(next_at(&o, "a") > now(&o));
        assert_eq!(o.bring_forward(StreamKind::Dm, "bob").await.unwrap(), 1);
        assert_eq!(next_at(&o, "a"), now(&o), "due at the route's install");
        script(&o, [AttemptOutcome::Sent]);
        o.pump().await.unwrap();
        assert_eq!(o.deps().store.lock().attempted.len(), 3);
        assert!(!waiting(&o, "a"), "the re-hint left");
        assert_eq!(state_of(&o, "a"), Some(SendState::Sent));
        assert_eq!(o.bring_forward(StreamKind::Dm, "bob").await.unwrap(), 0);
    };
    tokio::select! {
        () = o.append_loop() => unreachable!("the appender runs until its scope ends"),
        () = body => {}
    }
}
