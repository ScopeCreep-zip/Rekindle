//! The session end's leave (`leave_on_end`, plan C7.27, defect 100): the
//! calls' ends and the voice leave run at once, then stopping voice, then
//! the presence row, all inside the end's wait.

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::time::Instant;

use super::{leave_on_end, LEAVE_ON_END_WAIT};

/// The steps that ran, with when each finished.
#[derive(Clone, Default)]
struct Steps(Arc<Mutex<Vec<(&'static str, Duration)>>>);

impl Steps {
    /// A step that takes `took`, then records itself.
    fn step(
        &self,
        name: &'static str,
        took: Duration,
        started: Instant,
    ) -> impl std::future::Future<Output = ()> + Send + 'static {
        let steps = self.clone();
        async move {
            tokio::time::sleep(took).await;
            steps.0.lock().push((name, started.elapsed()));
        }
    }

    fn names(&self) -> Vec<&'static str> {
        self.0.lock().iter().map(|(name, _)| *name).collect()
    }

    fn at(&self, name: &str) -> Option<Duration> {
        (self.0.lock().iter()).find_map(|(n, at)| (*n == name).then_some(*at))
    }
}

/// A hung voice leave does not hold the calls' ends back; the end's wait
/// stops it there, and nothing after it runs.
#[tokio::test(start_paused = true)]
async fn a_hung_voice_leave_does_not_delay_the_call_ends() {
    let steps = Steps::default();
    let started = Instant::now();

    let outcome = leave_on_end(
        steps.step("calls ended", Duration::from_millis(20), started),
        std::future::pending(),
        steps.step("voice shut down", Duration::ZERO, started),
        Some(steps.step("presence written", Duration::ZERO, started)),
        LEAVE_ON_END_WAIT,
    )
    .await;

    assert_eq!(outcome, Err("end calls and announce voice leave"));
    assert_eq!(steps.names(), ["calls ended"]);
    assert_eq!(steps.at("calls ended"), Some(Duration::from_millis(20)));
    assert_eq!(started.elapsed(), LEAVE_ON_END_WAIT);
}

/// Hung call ends do not hold the voice leave back; once they finish,
/// voice stops and then the presence row is written, inside the wait.
#[tokio::test(start_paused = true)]
async fn hung_call_ends_do_not_delay_the_voice_leave() {
    let steps = Steps::default();
    let started = Instant::now();

    let outcome = leave_on_end(
        steps.step("calls ended", Duration::from_millis(1500), started),
        steps.step("voice left", Duration::from_millis(20), started),
        steps.step("voice shut down", Duration::ZERO, started),
        Some(steps.step("presence written", Duration::ZERO, started)),
        LEAVE_ON_END_WAIT,
    )
    .await;

    assert_eq!(outcome, Ok(()));
    assert_eq!(
        steps.names(),
        [
            "voice left",
            "calls ended",
            "voice shut down",
            "presence written"
        ]
    );
    assert_eq!(steps.at("voice left"), Some(Duration::from_millis(20)));
    assert_eq!(
        steps.at("presence written"),
        Some(Duration::from_millis(1500))
    );
}

/// Calls ended past the wait: the leave went, and stopping voice never
/// started ahead of the calls' ends.
#[tokio::test(start_paused = true)]
async fn the_wait_stops_call_ends_that_outlast_it() {
    let steps = Steps::default();
    let started = Instant::now();

    let outcome = leave_on_end(
        std::future::pending(),
        steps.step("voice left", Duration::from_millis(20), started),
        steps.step("voice shut down", Duration::ZERO, started),
        None::<std::future::Ready<()>>,
        LEAVE_ON_END_WAIT,
    )
    .await;

    assert_eq!(outcome, Err("end calls and announce voice leave"));
    assert_eq!(steps.names(), ["voice left"]);
}
