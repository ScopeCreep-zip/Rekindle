//! What a test waits on: something it can observe has happened.
//!
//! A test of a running session waits for an effect: a delivery recorded,
//! a phase reached, an admission decided. The effect comes when the
//! session gets to it, which no fixed time bounds on a loaded machine and
//! which any fixed time overshoots on an idle one. So whoever records
//! something a test may be waiting for says so ([`Events::happened`]), and
//! the test looks again at exactly those moments ([`Events::until`]); its
//! deadline bounds a session that never gets there, and is not what it
//! waits for.

use std::time::Duration;

/// A signal that something observable has happened.
#[derive(Debug, Default)]
pub struct Events {
    signal: tokio::sync::Notify,
    count: std::sync::atomic::AtomicU64,
}

impl Events {
    /// Something a waiting test may be looking for has happened. Called
    /// after it is recorded.
    pub fn happened(&self) {
        self.count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.signal.notify_waiters();
    }

    /// How many things have happened so far: for a wait that ended at
    /// its deadline to say whether nothing happened at all, or everything
    /// but what it waited for.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.count.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Wait until `holds`, looking again after everything that happens;
    /// whether it came to within `within`.
    pub async fn until(&self, within: Duration, mut holds: impl FnMut() -> bool) -> bool {
        let deadline = tokio::time::Instant::now() + within;
        loop {
            let happened = self.signal.notified();
            tokio::pin!(happened);
            // Registered before the look: what happens between the look
            // and the wait is not missed.
            happened.as_mut().enable();
            if holds() {
                return true;
            }
            if tokio::time::timeout_at(deadline, happened).await.is_err() {
                return holds();
            }
        }
    }
}

/// The signal every recorder of the fixture raises, and every test of a
/// process waits on: tests that run together wake one another to look
/// again, and each finds only what its own session recorded.
#[must_use]
pub fn observed() -> &'static Events {
    static OBSERVED: std::sync::OnceLock<Events> = std::sync::OnceLock::new();
    OBSERVED.get_or_init(Events::default)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use super::*;

    #[tokio::test]
    async fn a_wait_ends_at_what_it_waits_for_and_not_before() {
        let events = Arc::new(Events::default());
        let done = Arc::new(AtomicBool::new(false));
        let waiting = tokio::spawn({
            let (events, done) = (Arc::clone(&events), Arc::clone(&done));
            async move { events.until(Duration::from_secs(60), || done.load(Ordering::Acquire)).await }
        });
        // Something else happens: the wait looks, and goes on.
        events.happened();
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());

        done.store(true, Ordering::Release);
        events.happened();
        assert!(waiting.await.expect("the waiting task ran"), "it held at the next look");
    }

    #[tokio::test]
    async fn a_wait_for_what_never_happens_ends_at_its_deadline() {
        // A deadline that is now: the wait is over as soon as it begins.
        assert!(!Events::default().until(Duration::ZERO, || false).await);
    }

    #[tokio::test]
    async fn what_already_holds_is_not_waited_for() {
        assert!(Events::default().until(Duration::ZERO, || true).await);
    }
}
