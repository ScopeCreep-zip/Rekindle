//! Bring a peer's waiting rows forward (live finding L-FR2): an event that
//! makes the peer reachable again (a new route on their watched profile,
//! their accept opening the session) ends the wait at once instead of the
//! row's backoff, which counts attempts against a peer we could not reach.

use crate::deps::{OutboxDeps, OutboxError};
use crate::stream::StreamKind;
use rekindle_types::message::SendState;

use super::Outbox;

impl<D: OutboxDeps> Outbox<D> {
    /// Make every `queued` row of stream `kind:scope` due now, keeping its
    /// attempts (the backoff resumes where it was if this one fails too),
    /// and wake the engine; how many rows moved. A row that already landed
    /// (`sent`, awaiting its ack) keeps its re-ask: the peer holds it,
    /// unless its hint never left (hint-waiting, defect 175), which is due
    /// now as well. A queued attempt already in flight sees this wake if
    /// it defers.
    ///
    /// # Errors
    /// The storage failed.
    pub async fn bring_forward(&self, kind: StreamKind, scope: &str) -> Result<usize, OutboxError> {
        let stream = kind.stream(scope);
        let _schedule = self.attempting.schedule.lock().await;
        self.attempting.wake_stream(&stream);
        let now = self.now();
        let mut moved = 0;
        for row in self.deps.stream_rows(&stream).await? {
            if row.state != SendState::Queued || row.next_at <= now {
                continue;
            }
            // Written only while still `queued` (D22: never lowered).
            self.deps
                .reschedule_queued(&row.client_id, row.attempts, now)
                .await?;
            moved += 1;
        }
        // A row whose hint did not leave is due now too, landed or not
        // (defect 175): its next attempt re-hints it on the route this
        // install brought. D22's never-lowered rule is about state; a
        // landed row's state is untouched, only its schedule moves.
        moved += self.deps.bring_hint_forward(&stream, now).await?;
        if moved > 0 {
            self.wake.notify_one();
        }
        Ok(moved)
    }
}
