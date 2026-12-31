use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use super::{After, Done, Jobs, Lost};
use crate::store::fetch::Need;

fn is_pending(next: impl Future<Output = Done>) -> bool {
    let mut context = Context::from_waker(Waker::noop());
    matches!(pin!(next).poll(&mut context), Poll::Pending)
}

#[tokio::test]
async fn working_lasts_until_the_result_is_handled() {
    let mut jobs = Jobs::default();
    assert!(!jobs.is_working());
    let (send, receive) = tokio::sync::oneshot::channel();
    jobs.spawn(Lost::Quiet, async move {
        receive.await.expect("release request");
        Some(Done::Held(Vec::new()))
    });
    assert!(jobs.is_working());
    send.send(()).expect("request is waiting");
    tokio::task::yield_now().await;
    assert!(jobs.is_working(), "completed answers still need handling");
    assert!(matches!(jobs.next().await, Done::Held(_)));
    assert!(!jobs.is_working());
}

#[tokio::test]
async fn restart_survives_session_clear_and_reports_its_result_once() {
    let mut jobs = Jobs::default();
    let (send, receive) = tokio::sync::oneshot::channel();
    jobs.restarting
        .spawn(async move { receive.await.expect("release restart") });
    jobs.clear();
    assert!(
        jobs.is_restarting(),
        "session reset must not cancel service recovery"
    );
    assert!(jobs.is_working());
    send.send(Ok(rekindle_client::spawn::Started::Spawned { pid: 123 }))
        .expect("restart still waits");
    assert!(matches!(jobs.next().await, Done::Restarted(Ok(_))));
    assert!(!jobs.is_restarting());
    assert!(!jobs.is_working());
    assert!(is_pending(jobs.next()));
}

#[tokio::test]
async fn restart_panic_is_an_actionable_failure() {
    let mut jobs = Jobs::default();
    jobs.restarting
        .spawn(async { panic!("restart task failure") });
    assert!(matches!(jobs.next().await, Done::Restarted(Err(_))));
    assert!(!jobs.is_restarting());
}

#[tokio::test]
async fn a_request_that_panics_answers_with_what_it_was_for() {
    let mut jobs = Jobs::default();
    jobs.spawn(Lost::Fetch(Need::Friends), async {
        panic!("a fault in a request");
    });
    let Done::Broke(Lost::Fetch(need)) = jobs.next().await else {
        panic!("the fault is an answer");
    };
    assert_eq!(need, Need::Friends);
    assert!(jobs.lost.is_empty(), "nothing is kept of it");
}

#[tokio::test]
async fn a_panic_in_one_request_leaves_the_next_its_answer() {
    let mut jobs = Jobs::default();
    jobs.spawn(Lost::Asked(After::Say("Saved")), async {
        panic!("a fault in a request");
    });
    assert!(matches!(
        jobs.next().await,
        Done::Broke(Lost::Asked(After::Say("Saved")))
    ));
    jobs.spawn(Lost::Quiet, async { Some(Done::Held(Vec::new())) });
    assert!(matches!(jobs.next().await, Done::Held(held) if held.is_empty()));
}

#[tokio::test]
async fn a_forgotten_request_and_a_quiet_fault_answer_nothing() {
    let mut jobs = Jobs::default();
    jobs.spawn(Lost::Fetch(Need::Me), std::future::pending());
    jobs.clear();
    jobs.spawn(Lost::Quiet, async {
        panic!("a fault nobody waits on");
    });
    jobs.spawn(Lost::Quiet, async { Some(Done::Held(Vec::new())) });
    assert!(matches!(jobs.next().await, Done::Held(_)));
    tokio::task::yield_now().await;
    assert!(is_pending(jobs.next()), "nothing else answers");
}
