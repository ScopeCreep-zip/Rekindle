//! One subscribed connection's event stream (plan D3.2).
//!
//! Each subscribing connection gets its own ordered stream from the host's
//! journal, taken under the journal's lock: what followed the client's
//! cursor, then `Resumed`, then live frames, with no gap and no duplicate.
//! An event goes out only if the connection still holds `Authenticated`
//! clearance and its filters admit it. The connection's outbound queue is
//! awaited, so a slow client holds only its own stream back; if it falls
//! more than the journal's live capacity behind it is sent `InvalidSession`
//! and its stream ends, so it reloads rather than missing events.

use std::sync::Arc;

use rekindle_types::subscription_events::StreamFrame;
use tokio::sync::mpsc;
use uuid::Uuid;

use super::ServerState;
use crate::framing::encode_frame;
use crate::message::{fresh_id, Message, SecurityLevel, WIRE_VERSION};
use crate::protocol::BusPayload;

/// Start forwarding the stream after queuing the subscription reply.
pub(super) fn start(
    state: &Arc<ServerState>,
    conn_id: u64,
    tx: mpsc::Sender<Vec<u8>>,
    stream: rekindle_events::journal::PresentingStream,
) {
    let task = state
        .tasks
        .spawn(run(Arc::clone(state), conn_id, tx, stream));
    if let Some(previous) = state.streams.lock().insert(conn_id, task) {
        previous.abort();
    }
}

/// End `conn_id`'s stream (its connection closed).
pub(super) fn stop(state: &ServerState, conn_id: u64) {
    if let Some(task) = state.streams.lock().remove(&conn_id) {
        task.abort();
    }
}

async fn run(
    state: Arc<ServerState>,
    conn_id: u64,
    tx: mpsc::Sender<Vec<u8>>,
    mut stream: rekindle_events::journal::PresentingStream,
) {
    // A person's client hears again after the next unlock. An automation's
    // grant that is gone is gone for this connection, and one that waits for
    // an event is told so rather than left waiting.
    let mut revoked = state.registry.read().await.revocations();
    let automation = state.is_automation(conn_id).await;
    if !state.is_cleared(conn_id).await {
        // It was when it subscribed, a moment ago.
        reset(&state, &tx).await;
        return;
    }
    loop {
        // Biased, stopping first: a stopping server sends no more frames,
        // however many the journal holds ready.
        let frame = tokio::select! {
            biased;
            () = state.stopping.cancelled() => return,
            Ok(()) = revoked.changed(), if automation => {
                if state.is_cleared(conn_id).await {
                    continue;
                }
                reset(&state, &tx).await;
                return;
            }
            frame = stream.next() => frame,
        };
        let Some((frame, receipt)) = frame else {
            return;
        };
        if let StreamFrame::Event(sequenced) = &frame {
            // A lock lowers every client, and the next unlock admits only
            // the clients that identity trusts (plan D1).
            if !state.is_cleared(conn_id).await {
                if !automation {
                    continue;
                }
                reset(&state, &tx).await;
                return;
            }
            if !state.event_router.read().matches(conn_id, &sequenced.event) {
                continue;
            }
        }
        let Some(bytes) = encode(&state, &frame) else {
            continue;
        };
        if let Some(receipt) = receipt {
            receipt.deliver(|| {
                let router = state.event_router.read();
                usize::from(
                    matches!(&frame, StreamFrame::Event(event)
                    if router.matches(conn_id, &event.event))
                        && tx.try_send(bytes).is_ok(),
                )
            });
        } else if tx.send(bytes).await.is_err() {
            return;
        }
    }
}

/// Tell the client that its stream ends here. One whose connection closed
/// needs no telling.
async fn reset(state: &ServerState, tx: &mpsc::Sender<Vec<u8>>) {
    if let Some(bytes) = encode(state, &StreamFrame::InvalidSession) {
        let _ = tx.send(bytes).await;
    }
}

/// `frame` as the client decodes it.
fn encode(state: &ServerState, frame: &StreamFrame) -> Option<Vec<u8>> {
    let community_scope = match frame {
        StreamFrame::Event(sequenced) => sequenced.event.scope().community().map(String::from),
        StreamFrame::Resumed(_)
        | StreamFrame::InvalidSession
        | StreamFrame::HostStopping { .. } => None,
    };
    let msg: Message<BusPayload> = Message {
        wire_version: WIRE_VERSION,
        msg_id: fresh_id(),
        correlation_id: None,
        sender: Uuid::nil(),
        timestamp: Some(state.clock.now()),
        payload: BusPayload::Event(frame.clone()),
        security_level: SecurityLevel::Open,
        verified_sender_name: Some("server".to_string()),
        verified_sender_key: None,
        verified_sender_conn: None,
        agent_type: None,
        community_scope,
    };
    match encode_frame(&msg) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            tracing::warn!(error = %e, "event frame encode failed");
            None
        }
    }
}
