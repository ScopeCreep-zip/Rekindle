//! Heartbeat state machine — owns timer and miss-count lifecycle.
//!
//! Two-generation nonce model: ControlState is the SOLE AUTHORITY
//! for nonce state (last_ping_nonce, previous_ping_nonce). HeartbeatState
//! owns ONLY timer state (the outstanding PING's send time and the timer
//! of its answer window).
//!
//! A PONG is valid if it matches either the current or previous nonce
//! generation in ControlState. Stale PONGs (previous generation) reset
//! the miss count — the peer IS alive, the response was delayed.
//! Unsolicited PONGs (matching neither) are logged and discarded.
//!
//! # When a peer is judged silent
//!
//! A PING is unanswered when its answer window passes with no PONG. That
//! counts as a miss only if the peer also sent nothing at all in the
//! window: a peer that has sent anything is alive, whatever became of the
//! PONG (`IoProgress::since_received`, stamped by the read task on its own
//! thread, so it is current even while this lane waits for the executor).
//! Only miss_limit CONSECUTIVE misses are connection-fatal.
//!
//! The answer window is the configured one, and never less than three
//! probe timeouts of the round trip measured from this connection's own
//! PONGs ([`RoundTrip::probe_timeout`], RFC 9002 §6.2.1 over the RFC 6298
//! estimator). A PING and its PONG share the stream with everything else
//! the session carries, a 16 MiB chunk included, so the round trip is the
//! session's own measure of how long an answer takes; a window fixed
//! below it would call a peer dead for answering as fast as it has been.
//!
//! Every miss is reported with the connection's I/O progress at that
//! moment (`IoProgress::snapshot`): what was arriving, what was being
//! sent, and for how long.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Sleep;

use crate::v4::bulk::counters::BulkCounters;
use crate::v4::clock::{timer_at, Instant};
use crate::v4::handlers::channel::pong::{verify_and_apply, PongOutcome};
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::lane::state::ControlState;
use crate::v4::io::progress::{IoProgress, Snapshot};
// How long after a session is set up its peer's first answer is due is the
// time a handshake itself is given; it is also the most any measurement
// widens the answer window to.
use crate::v4::session::handshake::HANDSHAKE_DEADLINE;

/// The round trip of this connection's PINGs, estimated as RFC 6298 does a
/// retransmission timer's.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct RoundTrip {
    /// `None` until the first sample.
    smoothed: Option<Duration>,
    variance: Duration,
    latest: Duration,
}

impl RoundTrip {
    /// Take a sample: a PING's answer arrived `sample` after it was sent.
    fn update(&mut self, sample: Duration) {
        self.latest = sample;
        match self.smoothed {
            None => {
                self.smoothed = Some(sample);
                self.variance = sample / 2;
            }
            Some(smoothed) => {
                self.variance = (3 * self.variance + smoothed.abs_diff(sample)) / 4;
                self.smoothed = Some((7 * smoothed + sample) / 8);
            }
        }
    }

    /// How long to wait for an answer before taking it as late (RFC 9002
    /// §6.2.1): the smoothed round trip plus four times its variance.
    /// `None` before any sample.
    #[must_use]
    pub fn probe_timeout(&self) -> Option<Duration> {
        self.smoothed.map(|smoothed| smoothed + (4 * self.variance).max(crate::v4::clock::GRANULARITY))
    }
}

/// All heartbeat-related state for one connection.
/// Nonce state lives exclusively in ControlState — not duplicated here.
pub(crate) struct HeartbeatState {
    /// The configured answer window.
    timeout: Duration,
    progress: IoProgress,
    round_trip: RoundTrip,
    /// When the outstanding PING was sent; `None` with none outstanding.
    ping_sent_at: Option<Instant>,
    /// The timer of the outstanding PING's answer window. Set by
    /// [`Self::ping_sent`] and waited on only while a PING is outstanding
    /// ([`Self::answer_overdue`]): with none, what it is set to means
    /// nothing.
    answer_timer: Pin<Box<Sleep>>,
    counters: Arc<BulkCounters>,
}

impl HeartbeatState {
    pub fn new(timeout: Duration, counters: Arc<BulkCounters>, progress: IoProgress) -> Self {
        Self {
            timeout,
            progress,
            round_trip: RoundTrip::default(),
            ping_sent_at: None,
            answer_timer: Box::pin(tokio::time::sleep(Duration::ZERO)),
            counters,
        }
    }

    /// Completes when the outstanding PING's answer window has passed;
    /// never while no PING is outstanding.
    pub async fn answer_overdue(&mut self) {
        if self.ping_sent_at.is_none() {
            return std::future::pending().await;
        }
        self.answer_timer.as_mut().await;
    }

    /// How long before `now` the peer last sent anything.
    pub fn since_received(&self, now: Instant) -> Duration {
        self.progress.since_received(now)
    }

    /// The connection's I/O progress as of `now`, for reporting a late
    /// PONG.
    pub fn io(&self, now: Instant) -> Snapshot {
        self.progress.snapshot(now)
    }

    pub fn round_trip(&self) -> RoundTrip {
        self.round_trip
    }

    pub fn awaiting_pong(&self) -> bool {
        self.ping_sent_at.is_some()
    }

    /// How long a PING's answer is waited for: the configured window, and
    /// at least three probe timeouts of the measured round trip. Until
    /// the first answer has been measured there is no evidence of how
    /// long this peer takes, and it may still be setting its end up on
    /// its own schedule: the first answer is due by the setup deadline,
    /// the most lenient bound, which the measurements then tighten.
    ///
    /// The measurements widen the window no further than the setup
    /// deadline (or the configured window, if that is longer): a peer
    /// whose answers take longer than a whole setup is not answering.
    pub fn answer_window(&self, now: Instant) -> Duration {
        match self.round_trip.probe_timeout() {
            Some(probe) => self.timeout.max((3 * probe).min(HANDSHAKE_DEADLINE)),
            None => self.timeout.max(HANDSHAKE_DEADLINE.saturating_sub(self.progress.age(now))),
        }
    }

    /// A PING was sent at `now`: its answer is due within the answer
    /// window from then.
    pub fn ping_sent(&mut self, now: Instant) {
        self.ping_sent_at = Some(now);
        let due = timer_at(now + self.answer_window(now));
        self.answer_timer.as_mut().reset(due);
    }

    /// Stop waiting for the outstanding PING's answer: its window passed
    /// (it is then a miss or excused, the Control lane's decision), or its
    /// answer arrived.
    pub fn cancel_pong_timer(&mut self) {
        self.ping_sent_at = None;
    }

    /// Access counters for the control lane's timeout handler.
    pub fn counters(&self) -> &Arc<BulkCounters> {
        &self.counters
    }

    /// Apply a PONG to the heartbeat and the Control lane's nonce state.
    /// Whether it recovered the connection from Degraded.
    ///
    /// # Errors
    ///
    /// `Codec` for a malformed PONG, refused like any other frame.
    pub fn handle_pong(&mut self, now: Instant, state: &mut ControlState, payload: &[u8]) -> Result<bool, HandlerError> {
        let was_degraded = state.heartbeat_miss_count > 0;

        let outcome = verify_and_apply(
            now,
            &mut state.last_ping_nonce,
            &mut state.previous_ping_nonce,
            &mut state.heartbeat_miss_count,
            &mut state.peer_next_seq,
            &mut state.last_pong_received,
            payload,
        )?;

        match outcome {
            PongOutcome::Accepted => {
                self.counters.event(&self.counters.heartbeat_pongs_accepted);
                // The answer to the outstanding PING: a round trip sample.
                if let Some(sent_at) = self.ping_sent_at {
                    self.round_trip.update(now.saturating_duration_since(sent_at));
                    tracing::debug!(round_trip = ?self.round_trip, "PONG accepted");
                }
                self.cancel_pong_timer();
            }
            // The answer to an earlier PING, whose send time is gone: the
            // peer is alive, and no sample is taken.
            PongOutcome::AcceptedStale => {
                self.counters.event(&self.counters.heartbeat_stale_pongs);
                self.cancel_pong_timer();
            }
            PongOutcome::Discarded => {
                self.counters.event(&self.counters.heartbeat_unsolicited_pongs);
            }
        }

        Ok(was_degraded && state.heartbeat_miss_count == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn the_first_sample_is_the_estimate_with_half_of_it_as_variance() {
        let mut round_trip = RoundTrip::default();
        assert_eq!(round_trip.probe_timeout(), None);
        round_trip.update(100 * MS);
        // 100 + 4 * 50.
        assert_eq!(round_trip.probe_timeout(), Some(300 * MS));
    }

    #[test]
    fn steady_samples_bring_the_probe_timeout_down_to_the_round_trip() {
        let mut round_trip = RoundTrip::default();
        for _ in 0..64 {
            round_trip.update(100 * MS);
        }
        let probe = round_trip.probe_timeout().expect("sampled");
        assert!(probe >= 100 * MS && probe < 102 * MS, "{probe:?}");
    }

    #[test]
    fn a_slower_round_trip_widens_the_probe_timeout() {
        let mut round_trip = RoundTrip::default();
        for _ in 0..16 {
            round_trip.update(10 * MS);
        }
        let before = round_trip.probe_timeout().expect("sampled");
        round_trip.update(500 * MS);
        assert!(round_trip.probe_timeout().expect("sampled") > before + 100 * MS);
    }

    #[tokio::test]
    async fn the_first_answer_has_until_the_setup_deadline() {
        let start = Instant::from_nanos(1_000);
        let mut heartbeat = HeartbeatState::new(200 * MS, BulkCounters::new(), IoProgress::new(start));
        // With no round trip measured, what is left of the setup deadline.
        assert_eq!(heartbeat.answer_window(start), HANDSHAKE_DEADLINE);
        assert_eq!(heartbeat.answer_window(start + 1000 * MS), HANDSHAKE_DEADLINE - 1000 * MS);
        // Never less than the configured window, however old the session.
        assert_eq!(heartbeat.answer_window(start + HANDSHAKE_DEADLINE), 200 * MS);
        assert_eq!(heartbeat.answer_window(start + 10 * HANDSHAKE_DEADLINE), 200 * MS);
        // Once measured, the session's own age no longer matters.
        heartbeat.round_trip.update(10 * MS);
        assert_eq!(heartbeat.answer_window(start), 200 * MS);
    }

    #[tokio::test]
    async fn the_answer_window_is_the_configured_one_until_the_round_trip_exceeds_a_third_of_it() {
        let start = Instant::from_nanos(1_000);
        let mut heartbeat = HeartbeatState::new(200 * MS, BulkCounters::new(), IoProgress::new(start));

        for _ in 0..64 {
            heartbeat.round_trip.update(10 * MS);
        }
        assert_eq!(heartbeat.answer_window(start), 200 * MS);

        for _ in 0..64 {
            heartbeat.round_trip.update(300 * MS);
        }
        let widened = heartbeat.answer_window(start);
        assert!(widened >= 900 * MS && widened < 1000 * MS, "{widened:?}");

        // However slow the answers, the window stops at the setup deadline.
        for _ in 0..64 {
            heartbeat.round_trip.update(60_000 * MS);
        }
        assert_eq!(heartbeat.answer_window(start), HANDSHAKE_DEADLINE);
    }

    #[tokio::test]
    async fn a_ping_arms_its_answer_at_the_window_and_remembers_when_it_was_sent() {
        let start = Instant::from_nanos(1_000);
        let mut heartbeat = HeartbeatState::new(200 * MS, BulkCounters::new(), IoProgress::new(start));
        assert!(!heartbeat.awaiting_pong());
        heartbeat.round_trip.update(10 * MS);
        let sent = start + 50 * MS;
        heartbeat.ping_sent(sent);
        assert!(heartbeat.awaiting_pong());
        assert_eq!(heartbeat.answer_timer.deadline(), timer_at(sent + 200 * MS));
        heartbeat.cancel_pong_timer();
        assert!(!heartbeat.awaiting_pong());
    }
}
