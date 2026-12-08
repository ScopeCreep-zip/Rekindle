//! The op-log read that must reach a known entry (plan E3.3 D23), with the
//! counts a caller logs to see a stale head in the field.

use super::{page, read_log_after, walk_down, ChainError, ChainRead};
use crate::port::RecordPort;

/// Gap reads ([`RecordPort::read_newest_once`]) [`read_log_reaching`] runs
/// before it leaves a known head unreached.
pub const GAP_READS: usize = 3;

/// [`read_log_after`] for a reader that knows the chain reaches
/// `at_least` (a departure recorded that head, plan E3.3 D23): when the read
/// stops below it, a get having settled on an older head that the closest
/// replicas still agree on (0.5.8 `get_value.rs:49-88`), the head is read
/// from the newest value a transaction's node set holds, up to
/// [`GAP_READS`] times. The read returned can still stop short; the caller
/// keeps the gap open.
///
/// # Errors
/// As [`read_log_after`]; a failed gap read only counts against the
/// bound.
pub async fn read_log_reaching(
    port: &dyn RecordPort,
    record: &str,
    head_subkey: u32,
    cursor: u64,
    at_least: u64,
) -> Result<ChainRead, ChainError> {
    Ok(
        read_log_reaching_traced(port, record, head_subkey, cursor, at_least)
            .await?
            .read,
    )
}

/// A [`read_log_reaching`] result with how it was reached.
pub struct ReachingRead {
    /// The entries read, as [`read_log_reaching`] returns them.
    pub read: ChainRead,
    /// Reads made: 1 when the first read reached `at_least`.
    pub reads: usize,
    /// The DHT seq of the head value a gap read reached it with.
    pub head_seq: Option<u32>,
}

/// [`read_log_reaching`], also answering the reads it made and the head
/// value's seq when a gap read reached the entry.
///
/// # Errors
/// As [`read_log_reaching`].
pub async fn read_log_reaching_traced(
    port: &dyn RecordPort,
    record: &str,
    head_subkey: u32,
    cursor: u64,
    at_least: u64,
) -> Result<ReachingRead, ChainError> {
    let read = read_log_after(port, record, head_subkey, cursor).await?;
    let mut reads = 1;
    if read.last_seq >= at_least {
        return Ok(ReachingRead {
            read,
            reads,
            head_seq: None,
        });
    }
    for _ in 0..GAP_READS {
        reads += 1;
        let Ok(Some(value)) = port.read_newest_once(record, head_subkey).await else {
            continue;
        };
        let Some(newest) = page::decode_head(&value.data)?.map(|h| h.newest) else {
            continue;
        };
        if newest.last_seq >= at_least {
            let read = ChainRead {
                last_seq: newest.last_seq,
                entries: walk_down(port, Some(newest), cursor).await?,
                retired_gap: None,
            };
            return Ok(ReachingRead {
                read,
                reads,
                head_seq: Some(value.seq),
            });
        }
    }
    Ok(ReachingRead {
        read,
        reads,
        head_seq: None,
    })
}
