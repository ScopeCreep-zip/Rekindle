//! Bringing a peer's waiting rows forward (live finding L-FR2).

use super::*;

#[tokio::test]
async fn an_in_flight_deferral_keeps_only_its_own_stream_wake() {
    let o = outbox();
    let kind = StreamKind::FriendHandshake;
    o.enqueue(entry(kind, "bob", "reset"), ()).await.unwrap();
    o.enqueue(entry(kind, "carol", "other"), ()).await.unwrap();
    script(&o, [AttemptOutcome::Deferred, AttemptOutcome::Deferred]);
    let hold = Arc::new(tokio::sync::Notify::new());
    o.deps().store.lock().attempt_hold = Some(Arc::clone(&hold));
    let mut pass = Box::pin(o.pump());
    assert!(futures::poll!(&mut pass).is_pending());
    assert_eq!(o.deps().store.lock().attempted.len(), 2);

    // The reset's stored schedule is still due while the call is in flight.
    assert_eq!(o.bring_forward(kind, "bob").await.unwrap(), 0);
    hold.notify_waiters();
    pass.await.unwrap();
    let reset = o.deps().row("reset").await.unwrap().unwrap();
    assert_eq!((reset.next_at, reset.attempts), (1_000, 1));
    let other = o.deps().row("other").await.unwrap().unwrap();
    assert!(other.next_at > 1_000);

    o.deps().store.lock().attempt_hold = None;
    script(&o, [AttemptOutcome::Deferred]);
    o.pump().await.unwrap();
    let reset = o.deps().row("reset").await.unwrap().unwrap();
    assert_eq!(reset.attempts, 2);
    assert!(reset.next_at > 1_000, "the next failure backs off");
}

/// A handshake row backing off after unanswered calls is due at once when
/// the peer's route changes, with its attempts kept; without
/// [`Outbox::bring_forward`] it waits its backoff and the pass skips it.
#[tokio::test]
async fn a_backing_off_handshake_row_is_due_at_once_when_brought_forward() {
    let o = outbox();
    // Each call times out: the row is deferred and backs off.
    script(&o, [AttemptOutcome::Deferred]);
    o.enqueue(entry(StreamKind::FriendHandshake, "bob", "h"), ())
        .await
        .unwrap();
    o.pump().await.unwrap();
    script(&o, [AttemptOutcome::Deferred]);
    o.enqueue(entry(StreamKind::Dm, "carol", "d"), ())
        .await
        .unwrap();
    o.pump().await.unwrap();
    let waiting = o.deps().row("h").await.unwrap().unwrap();
    assert!(waiting.next_at > 1_000, "the unanswered row backs off");
    assert_eq!(waiting.attempts, 1);
    // Another peer's stream is not touched.
    let carol = o.deps().row("d").await.unwrap().unwrap();
    assert!(carol.next_at > 1_000);
    assert_eq!(
        o.bring_forward(StreamKind::FriendHandshake, "bob")
            .await
            .unwrap(),
        1
    );
    let due = o.deps().row("h").await.unwrap().unwrap();
    assert_eq!((due.next_at, due.attempts), (1_000, 1));
    assert_eq!(
        o.deps().row("d").await.unwrap().unwrap().next_at,
        carol.next_at
    );
    script(&o, [AttemptOutcome::Receipted]);
    o.pump().await.unwrap();
    let attempted = o.deps().store.lock().attempted.clone();
    assert_eq!(
        attempted,
        ["h", "d", "h"],
        "the brought-forward row was attempted"
    );
}

/// A receipt row queued for its first eligibility time is not brought
/// forward by a route wake, and the pass before it skips it; at the time
/// it goes.
#[tokio::test]
async fn a_row_waiting_for_its_first_eligibility_time_keeps_it() {
    let o = outbox();
    let kind = StreamKind::FriendHandshake;
    o.enqueue_eligible_at(
        entry(kind, "bob", "receipt"),
        Vec::new(),
        Vec::new(),
        (),
        7_000,
    )
    .await
    .unwrap();
    assert_eq!(o.bring_forward(kind, "bob").await.unwrap(), 0);
    let row = o.deps().row("receipt").await.unwrap().unwrap();
    assert_eq!((row.next_at, row.attempts), (7_000, 0));
    o.pump().await.unwrap();
    assert_eq!(o.deps().store.lock().attempted, Vec::<String>::new());
}

/// Before any attempt, the row's payload can be replaced; once a run
/// claimed its stream, or after its attempt, it cannot.
#[tokio::test]
async fn an_unattempted_row_takes_a_new_payload_and_an_attempted_one_does_not() {
    let o = outbox();
    let kind = StreamKind::FriendHandshake;
    o.enqueue_eligible_at(
        entry(kind, "bob", "receipt"),
        Vec::new(),
        Vec::new(),
        (),
        1_000,
    )
    .await
    .unwrap();
    assert!(o
        .amend_unattempted(kind, "bob", "receipt", b"merged".to_vec())
        .await
        .unwrap());
    assert_eq!(
        o.deps().row("receipt").await.unwrap().unwrap().payload,
        b"merged"
    );

    script(&o, [AttemptOutcome::Deferred, AttemptOutcome::Deferred]);
    let hold = Arc::new(tokio::sync::Notify::new());
    o.deps().store.lock().attempt_hold = Some(Arc::clone(&hold));
    let mut pass = Box::pin(o.pump());
    assert!(futures::poll!(&mut pass).is_pending());
    assert!(
        !o.amend_unattempted(kind, "bob", "receipt", b"late".to_vec())
            .await
            .unwrap(),
        "a claimed row is never amended"
    );
    hold.notify_waiters();
    pass.await.unwrap();
    assert!(
        !o.amend_unattempted(kind, "bob", "receipt", b"late".to_vec())
            .await
            .unwrap(),
        "an attempted row is never amended"
    );
    assert_eq!(
        o.deps().row("receipt").await.unwrap().unwrap().payload,
        b"merged"
    );
}
