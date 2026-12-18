//! A landed `dm` row's hint sent again (live A/B finding 64), and how it
//! went: only a hint that left clears the row's owed hint (defect 175).

use super::outbox::{frame_row, Framed, RowAttempt};
use super::send;
use crate::operations::friend::FriendHost;

/// Hint `row` again, a chain entry whose append landed and whose `DmAck`
/// has not come (live A/B finding 64): the peer's acks are never queued
/// (`dm::ack`), so a lost one is asked for again only by this resend. It is
/// framed afresh (the landed frame again would be dropped as a duplicate
/// before the peer applies and acks it, `frame::open`) under the same
/// stream seq and `sent_at`, and is not appended again: the entry is on the
/// chain. An acked row is gone from the outbox (`Outbox::acknowledge`), so
/// it is never hinted again. It stays sent whatever the hint does; how the
/// hint went decides whether it is still owed (defect 175).
pub(super) async fn rehint(host: &dyn FriendHost, to: &str, row: &RowAttempt<'_>) -> Rehint {
    // The re-send's reason (E2.5i R1-3): the row landed and is still here,
    // so no `DmAck` named its seq and none's `through` covered its entry.
    tracing::debug!(to = %to, stream_seq = row.stream_seq,
        "re-hint: landed, no DmAck names or covers it yet");
    match frame_row(host, to, row, false).await {
        Ok(
            Framed::Entry {
                hint: datagram,
                type_id,
                ..
            }
            | Framed::Record(datagram, type_id),
        ) => match send::route_send_datagram(host, to, &datagram, type_id).await {
            Ok(true) => {
                super::route_health::sent(host, to, type_id);
                Rehint::Transmitted
            }
            Ok(false) => {
                tracing::debug!("re-hint deferred: no route");
                Rehint::NoRoute
            }
            Err(e) => {
                tracing::debug!(to = %to, error = %e, "landed entry re-hint not sent");
                Rehint::Failed
            }
        },
        Err(outcome) => {
            tracing::debug!(to = %to, ?outcome, "landed entry re-hint not framed");
            Rehint::Failed
        }
    }
}

/// How a landed row's re-hint went: only a hint that left clears the
/// row's owed hint (defect 175).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rehint {
    /// The hint left this device.
    Transmitted,
    /// No usable route took it (an evicted route awaiting an answer
    /// included), or the peer shows unreachable.
    NoRoute,
    /// It could not be framed or sent.
    Failed,
}
