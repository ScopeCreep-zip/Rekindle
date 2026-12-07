//! Data lane task — Stream (0x02) frames + bulk decrypt + transfer credit.
//!
//! select! arms:
//! - the inbox — inline stream frames (open/ack/payload/...) and the
//!   peer's CHANNEL_CREDIT, rerouted from the Control lane
//! - BulkDecrypted — rayon-decrypted chunks → the inbound transfer
//!   (`handlers::stream::transfer`) → delivery; inbound audit link
//!   forwarded to audit_merge
//! - SentChunk — our sealed bulk chunks: the link of each is forwarded to
//!   audit_merge
//! - DataCommand — the application abandoning an inbound transfer, or
//!   forgetting a suspended one
//! - released — the application let go of chunks: credit is granted
//! - a suspended transfer's time — the first of the transfers this
//!   session keeps suspended has gone uncontinued for as long as they are
//!   kept: it ends as failed (`stream::resume`)
//!
//! A transfer has no frame of this lane's to end it: it ends at the last
//! chunk its OPEN announced (`stream::inbound`), and its sender's
//! registration at the peer's answer (`bulk::send::Granter::answered`).
//!
//! The lane waits on nothing an application controls. What it delivers
//! goes on a channel without a depth (`BulkDataSignal`), bounded by the
//! credit it has granted the peer: an application that does not read
//! holds back the transfers it does not read, by their senders running
//! out of credit, and nothing else of the session.
//!
//! The task returns why it ended when the reason is its own
//! (`lane::LaneEnd`): a frame it could not apply, a chunk a worker did
//! not open, a channel it sends on gone or stalled. It returns nothing
//! when its inbox closed, which is the read task's end and the Control
//! lane's to judge. Then it first takes what the read task had already
//! handed the workers, so that what was received is delivered; and
//! however it ends, every inbound transfer still open is suspended for a
//! later session to continue, or ends as failed for the application when
//! it is not kept.

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::v4::bulk::recv::{BulkDecryptResult, Pipeline};
use crate::v4::bulk::SentChunkQueue;
use crate::v4::codec::channel::credit as session_credit;
use crate::v4::codec::stream::credit as transfer_credit;
use crate::v4::io::read_task::SessionOutcome;
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::stream::inbound::Grant;
use crate::v4::codec::channel::error::Cause;
use crate::v4::wire::frame_kind::{ChannelKind, FrameType, StreamKind};
use crate::v4::wire::outbound::{OutboundFrame, Payload};

use super::state::DataState;
use super::{FrameLoop, LaneExit, LaneShutdown};

/// What the application tells the Data lane to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataCommand {
    /// The application no longer wants the inbound transfer on the stream:
    /// it ends as failed locally and the sender is told (STREAM_NACK,
    /// `ReceiverAbandoned`), as QUIC's STOP_SENDING.
    AbandonInbound { stream_id: u8 },
    /// The application no longer holds what it was given of the suspended
    /// transfer: it is kept no longer and ends as failed. Its sender is
    /// told when it next tries to continue it (STREAM_RESUME_DENY).
    ForgetSuspended { transfer_id: uuid::Uuid },
}

/// The connection's lanes have ended: nothing more can be asked of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionClosed;

impl std::fmt::Display for ConnectionClosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("connection closed")
    }
}

impl std::error::Error for ConnectionClosed {}

/// Abandon the peer's inbound transfer on `stream_id`, for the application
/// of either end: the transfer ends as failed for it, after whatever of it
/// is already queued, and the peer is told (STREAM_NACK,
/// `ReceiverAbandoned`), so it stops sending. Nothing happens when no
/// transfer is open on the stream.
///
/// # Errors
///
/// `ConnectionClosed` when the connection's lanes have ended.
pub async fn abandon_inbound(commands: &mpsc::Sender<DataCommand>, stream_id: u8) -> Result<(), ConnectionClosed> {
    commands.send(DataCommand::AbandonInbound { stream_id }).await.map_err(|_| ConnectionClosed)
}

/// Forget the peer's suspended transfer `transfer_id`, for the application
/// of either end: it is kept no longer, and ends as failed for the
/// application of the session that suspended it. Nothing happens when
/// nothing is kept of it.
///
/// # Errors
///
/// `ConnectionClosed` when the connection's lanes have ended.
pub async fn forget_suspended(commands: &mpsc::Sender<DataCommand>, transfer_id: uuid::Uuid) -> Result<(), ConnectionClosed> {
    commands.send(DataCommand::ForgetSuspended { transfer_id }).await.map_err(|_| ConnectionClosed)
}

/// Completes at `at`; never, with nothing to wait for.
async fn reached(at: Option<crate::v4::clock::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(crate::v4::clock::timer_at(at)).await,
        None => std::future::pending().await,
    }
}

type DecryptedQueue =
    rekindle_transport_buff::DispatchQueue<BulkDecryptResult, rekindle_transport_buff::adapters::tokio::TokioWake>;

pub async fn run(
    mut rx: crate::v4::io::control_loop::LaneInbox,
    mut state: DataState,
    mut frame_loop: FrameLoop,
    router: Arc<dyn FrameRouter>,
    info: ConnectionInfo,
    bulk_decrypted_queue: Arc<DecryptedQueue>,
    decrypt_pipeline: Pipeline,
    sent_chunk_queue: SentChunkQueue,
    sent_chunk_wake: rekindle_transport_buff::adapters::tokio::TokioWake,
    mut data_command_rx: mpsc::Receiver<DataCommand>,
) -> super::LaneEnd {
    tracing::debug!("data lane: task started");
    let end = serve(
        &mut rx, &mut state, &mut frame_loop, router.as_ref(), &info,
        &bulk_decrypted_queue, &sent_chunk_queue, &sent_chunk_wake,
        &mut data_command_rx,
    )
    .await;
    if end.is_none() {
        take_what_was_read(&mut state, &mut frame_loop, &bulk_decrypted_queue, &decrypt_pipeline, &sent_chunk_queue).await;
    }
    session_ended(&mut state);
    tracing::debug!(?end, "data lane: task exiting");
    end
}

/// The lane's loop: until its inbox closes (`None`) or it ends for a
/// reason of its own.
async fn serve(
    rx: &mut crate::v4::io::control_loop::LaneInbox,
    state: &mut DataState,
    frame_loop: &mut FrameLoop,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    bulk_decrypted_queue: &DecryptedQueue,
    sent_chunk_queue: &SentChunkQueue,
    sent_chunk_wake: &rekindle_transport_buff::adapters::tokio::TokioWake,
    data_command_rx: &mut mpsc::Receiver<DataCommand>,
) -> super::LaneEnd {
    let bulk_decrypt_wake = bulk_decrypted_queue.wake_sink().clone();
    let released = Arc::clone(state.inbound.released());

    // The session's first grant: its window, and the window each of the
    // peer's transfers starts with.
    if let Err(shutdown) = drain_after(state, frame_loop).await {
        tracing::debug!(?shutdown, "data lane: first grant not sent — exiting");
        return Some(shutdown.outcome());
    }

    loop {
        // Looked at anew each turn: a frame or a command of the turn
        // before may have suspended a transfer, continued one or
        // forgotten one.
        let suspended_until = state.transfers().next_expiry();
        tokio::select! {
            biased;

            frame = rx.recv() => {
                let Some(frame) = frame else {
                    tracing::debug!("data lane: the read task ended");
                    return None;
                };
                tracing::debug!(session_seq = frame.envelope.session_seq, "data lane: inline frame received");
                let handled = frame_loop
                    .handle_frame(frame, None, |parts, outbound| {
                        crate::v4::dispatch::inbound::dispatch_data(state, router, info, outbound, parts)
                    })
                    .await;
                if let Err(exit) = handled {
                    tracing::debug!(?exit, "data lane: exiting");
                    return Some(exit.outcome());
                }
                if let Err(shutdown) = drain_after(state, frame_loop).await {
                    tracing::debug!(?shutdown, "data lane: drain after a frame failed — exiting");
                    return Some(shutdown.outcome());
                }
            }

            () = bulk_decrypt_wake.notified() => {
                while let Some((session_seq, result)) = bulk_decrypted_queue.pop() {
                    tracing::debug!(session_seq, "data lane: bulk decrypt result");
                    if let Err(outcome) = handle_bulk_decrypted(state, session_seq, result, frame_loop).await {
                        tracing::debug!(?outcome, "data lane: bulk decrypt fatal — exiting");
                        return Some(outcome);
                    }
                }
                if let Err(shutdown) = drain_after(state, frame_loop).await {
                    tracing::debug!(?shutdown, "data lane: drain after bulk decrypt failed — exiting");
                    return Some(shutdown.outcome());
                }
            }

            () = sent_chunk_wake.notified() => {
                if let Err(shutdown) = forward_sent_chunks(frame_loop, sent_chunk_queue).await {
                    tracing::debug!(?shutdown, "data lane: sent chunks not forwarded — exiting");
                    return Some(shutdown.outcome());
                }
            }

            Some(command) = data_command_rx.recv() => {
                match command {
                    DataCommand::AbandonInbound { stream_id } => state.transfers().abandon(stream_id),
                    DataCommand::ForgetSuspended { transfer_id } => state.transfers().forget(transfer_id),
                }
                if let Err(shutdown) = drain_after(state, frame_loop).await {
                    tracing::debug!(?shutdown, "data lane: drain after the application's command failed — exiting");
                    return Some(shutdown.outcome());
                }
            }

            // A transfer kept suspended has gone uncontinued for as long
            // as it is kept.
            () = reached(suspended_until) => {
                state.transfers().expire(crate::v4::clock::now());
            }

            // The application let go of chunks: what that makes due is
            // granted.
            () = released.changed() => {
                if let Err(shutdown) = drain_after(state, frame_loop).await {
                    tracing::debug!(?shutdown, "data lane: grant not sent — exiting");
                    return Some(shutdown.outcome());
                }
            }

            else => {
                tracing::debug!("data lane: all channels closed — exiting");
                return None;
            }
        }
    }
}

/// The read task has ended and the inbox is empty. The chunks it handed
/// the workers before it ended are still taken, each as it is opened, so
/// that a transfer whose last chunk was received completes and what was
/// received is delivered ahead of the session's end. Sends that find
/// their channel gone end it early: the session is over either way.
async fn take_what_was_read(
    state: &mut DataState,
    frame_loop: &mut FrameLoop,
    bulk_decrypted_queue: &DecryptedQueue,
    decrypt_pipeline: &Pipeline,
    sent_chunk_queue: &SentChunkQueue,
) {
    let opened = bulk_decrypted_queue.wake_sink().clone();
    loop {
        while let Some((session_seq, result)) = bulk_decrypted_queue.pop() {
            if let Err(outcome) = handle_bulk_decrypted(state, session_seq, result, frame_loop).await {
                tracing::debug!(?outcome, "data lane: a chunk read before the end was not taken");
                return;
            }
        }
        // Every packet in the pipeline has its place until this lane has
        // taken its result: idle, nothing more is coming.
        if decrypt_pipeline.is_idle() {
            break;
        }
        opened.notified().await;
    }
    let settled = async {
        forward_sent_chunks(frame_loop, sent_chunk_queue).await?;
        drain_after(state, frame_loop).await
    };
    if let Err(shutdown) = settled.await {
        tracing::debug!(?shutdown, "data lane: what the last chunks owed was not sent");
    }
}

/// The lane is ending: every inbound transfer still open is suspended for
/// a later session to continue, or ends as failed for the application
/// when it is not kept; either after whatever of it is queued.
fn session_ended(state: &mut DataState) {
    state.transfers().session_ended(crate::v4::clock::now());
}

// ── Bulk decrypt handling ───────────────────────────────────────

/// Take a bulk-decrypted chunk into its inbound transfer, then chain its
/// inbound link. A chunk the transfer refuses is answered with a
/// STREAM_NACK; the session continues. The chunk's place in the decrypt
/// pipeline and its bytes in the pending-bytes budget are held until its
/// link is with the audit chains, and freed on return.
///
/// # Errors
///
/// How the session ends when the packet at `session_seq` was not opened
/// ([`not_opened`]), when the chunk is one the peer had no credit for
/// (answered with a CHANNEL_ERROR first), or when the audit chains are
/// gone.
async fn handle_bulk_decrypted(
    state: &mut DataState,
    session_seq: u64,
    result: BulkDecryptResult,
    frame_loop: &mut FrameLoop,
) -> Result<(), SessionOutcome> {
    let chunk = result.map_err(|error| {
        tracing::error!(session_seq, %error, "handle_bulk_decrypted: FATAL — session terminating");
        not_opened(session_seq, &error)
    })?;
    let (stream_id, chunk_index, kind, inbound_link) = (chunk.stream_id, chunk.chunk_index, chunk.kind, chunk.link_input);

    let mut transfer = state.transfers();
    let fatal = match transfer.bulk_chunk(stream_id, chunk_index, chunk.plaintext, chunk.chunk_digest, inbound_link.session_seq) {
        Ok(()) => None,
        Err(error) if error.is_session_fatal() => Some(error),
        // A chunk its transfer refuses is answered where it is refused,
        // naming the transfer (`Inbound::refuse`); an error that reaches
        // here names none.
        Err(error) => {
            tracing::warn!(stream_id, chunk_index, %error, "bulk chunk refused");
            transfer.outbound.push(error.stream_nack(stream_id, None, chunk_index));
            None
        }
    };
    frame_loop.audit_tx()
        .send(crate::v4::io::control_loop::audit_merge::ChainInput::Inbound(inbound_link))
        .await
        .map_err(|_| LaneShutdown::Closed.outcome())?;
    let Some(error) = fatal else { return Ok(()) };
    // As a session-fatal inline frame is answered (`FrameLoop::
    // handle_frame`): the peer is told why its session ends.
    tracing::error!(%error, session_seq, "session-fatal bulk chunk");
    let cause = Cause { session_seq, frame: Some(FrameType::Stream(kind)) };
    if let Err(shutdown) = frame_loop.emit(error.channel_error(cause)).await {
        tracing::debug!(?shutdown, "data lane: CHANNEL_ERROR not sent");
    }
    Err(LaneExit::Fatal(error).outcome())
}

/// How the session ends when a worker did not open the bulk packet at
/// `session_seq`: as it ends when the read task fails the same check on
/// a packet it opens itself. A packet of a reliable, authenticated stream
/// that does not verify is not one the peer sent.
fn not_opened(session_seq: u64, error: &crate::v4::bulk::recv::RecvDispatchError) -> SessionOutcome {
    use crate::v4::bulk::recv::RecvDispatchError;
    match error {
        RecvDispatchError::FrameTooShort { len } => SessionOutcome::FrameMalformed {
            lane: crate::v4::wire::lane::Lane::Data,
            body_len: u32::try_from(*len).unwrap_or(u32::MAX),
        },
        RecvDispatchError::HeaderMacFailed => SessionOutcome::HeaderMacFailed { session_seq },
        RecvDispatchError::AeadFailed => SessionOutcome::AeadVerificationFailed { session_seq },
        RecvDispatchError::WorkerPanic => SessionOutcome::WorkerPanicked { session_seq },
    }
}

// ── Sent chunks ─────────────────────────────────────────────────

/// Forward the link of every chunk sealed since the last call to the
/// outbound chain.
async fn forward_sent_chunks(frame_loop: &FrameLoop, sent_chunk_queue: &SentChunkQueue) -> Result<(), LaneShutdown> {
    while let Some((_, sent)) = sent_chunk_queue.pop() {
        // `sent.sealing` is let go after this send: the chunk is in the
        // sealing pipeline until its link is with the chains.
        frame_loop
            .audit_tx()
            .send(crate::v4::io::control_loop::audit_merge::ChainInput::Outbound(sent.link))
            .await
            .map_err(|_| LaneShutdown::Closed)?;
    }
    Ok(())
}

// ── What a step owes the peer ───────────────────────────────────

/// The frame that carries `grant`.
fn grant_frame(grant: Grant) -> OutboundFrame {
    match grant {
        Grant::Session { chunk_limit, stream_window_chunks } => {
            let credit = session_credit::CreditPayload { session_chunk_limit: chunk_limit, stream_window_chunks };
            OutboundFrame::Channel {
                kind: ChannelKind::Credit,
                payload: Payload::write(|buf| session_credit::encode(&credit, buf)),
            }
        }
        Grant::Transfer { stream_id, transfer_id, chunk_limit } => {
            let credit = transfer_credit::StreamCreditPayload { transfer_id, chunk_limit };
            OutboundFrame::Data {
                stream_id,
                kind: StreamKind::Credit,
                chunk_index: 0,
                payload: Payload::write(|buf| transfer_credit::encode(&credit, buf)),
            }
        }
    }
}

/// What a step of the lane owes the peer after it: its answers, then the
/// credit the application's reading has made due.
///
/// # Errors
///
/// `Closed` when the application has dropped its end of the bulk channel
/// (nothing delivered would be taken); otherwise why a frame was not
/// sent.
async fn drain_after(state: &mut DataState, frame_loop: &mut FrameLoop) -> Result<(), LaneShutdown> {
    if state.deliveries.is_closed() {
        return Err(LaneShutdown::Closed);
    }
    let DataState { inbound, pending_outbound, .. } = state;
    inbound.grants_due(|grant| pending_outbound.push(grant_frame(grant)));
    for frame in pending_outbound.drain(..) {
        frame_loop.emit(frame).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::bulk::recv::RecvDispatchError;
    use crate::v4::wire::lane::Lane;

    #[test]
    fn every_way_a_worker_fails_to_open_a_packet_ends_the_session_as_itself() {
        let ended = |error| not_opened(7, &error);
        assert!(matches!(
            ended(RecvDispatchError::FrameTooShort { len: 12 }),
            SessionOutcome::FrameMalformed { lane: Lane::Data, body_len: 12 }
        ));
        assert!(matches!(ended(RecvDispatchError::HeaderMacFailed), SessionOutcome::HeaderMacFailed { session_seq: 7 }));
        assert!(matches!(ended(RecvDispatchError::AeadFailed), SessionOutcome::AeadVerificationFailed { session_seq: 7 }));
        // A panic names the packet it lost, and is not reported as any
        // verification's failure.
        assert!(matches!(ended(RecvDispatchError::WorkerPanic), SessionOutcome::WorkerPanicked { session_seq: 7 }));
    }
}
