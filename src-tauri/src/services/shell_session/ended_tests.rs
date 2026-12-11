//! The session end's calls and voice leave run at once (defect 100).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::{at_once, LEAVE_ON_END_WAIT};

/// A hung voice leave does not hold the calls' ends back, and the end's
/// wait still bounds the whole.
#[tokio::test]
async fn a_hung_voice_leave_does_not_delay_the_call_ends() {
    let ended = AtomicBool::new(false);
    let calls = async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        ended.store(true, Ordering::SeqCst);
    };
    let started = std::time::Instant::now();
    let outcome = tokio::time::timeout(
        Duration::from_millis(300),
        at_once(calls, std::future::pending()),
    )
    .await;
    assert!(outcome.is_err(), "the hung leave keeps the pair running");
    assert!(ended.load(Ordering::SeqCst), "the calls ended meanwhile");
    assert!(started.elapsed() < LEAVE_ON_END_WAIT);
}

/// The reverse: hung call ends do not hold the voice leave back.
#[tokio::test]
async fn hung_call_ends_do_not_delay_the_voice_leave() {
    let left = AtomicBool::new(false);
    let voice = async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        left.store(true, Ordering::SeqCst);
    };
    let outcome = tokio::time::timeout(
        Duration::from_millis(300),
        at_once(std::future::pending(), voice),
    )
    .await;
    assert!(outcome.is_err(), "the hung call ends keep the pair running");
    assert!(
        left.load(Ordering::SeqCst),
        "the voice leave went meanwhile"
    );
}
