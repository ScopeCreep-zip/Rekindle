//! Rows that wait for a first eligibility time, and take more in before
//! it (the receipt-delivery decision): a coalesced DM receipt is stored
//! as its row the moment it is owed, due only after its randomized
//! coalescing delay, so a quit or a crash inside the delay no longer loses
//! it, and receipts owed meanwhile join it instead of queueing their own.

use super::{Enqueued, Entry, Outbox};
use crate::deps::{OutboxDeps, OutboxError};
use crate::stream::StreamKind;

impl<D: OutboxDeps> Outbox<D> {
    /// [`Self::enqueue_waiting`], first attempted at `eligible_at` (epoch
    /// ms; never past the row's deadline). A route wake does not bring it
    /// forward before then ([`Self::bring_forward`]).
    ///
    /// # Errors
    /// The storage failed; nothing was queued.
    pub async fn enqueue_eligible_at(
        &self,
        entry: Entry,
        waits_for: Vec<String>,
        takes_over: Vec<String>,
        echo: D::Echo,
        eligible_at: i64,
    ) -> Result<Enqueued, OutboxError> {
        let mut row = self.new_row(entry);
        row.waits_for = waits_for;
        row.takes_over = takes_over;
        row.next_at = row.next_at.max(eligible_at).min(row.deadline);
        self.enqueue_row(row, echo).await
    }

    /// Replace the payload of `client_id`, a row of stream `kind:scope`,
    /// while no attempt of it has begun: checked under the appenders' gate,
    /// which a claim takes too, against the streams in flight, so a run
    /// never sends a payload this replaced. Whether it was replaced
    /// (`false`: claimed, attempted, settled or gone; queue a new row).
    ///
    /// # Errors
    /// The storage failed.
    pub async fn amend_unattempted(
        &self,
        kind: StreamKind,
        scope: &str,
        client_id: &str,
        payload: Vec<u8>,
    ) -> Result<bool, OutboxError> {
        let _gate = self.appends.gate.lock().await;
        if self.attempting.streams().contains(&kind.stream(scope)) {
            return Ok(false);
        }
        self.deps.amend_unattempted(client_id, payload).await
    }
}
