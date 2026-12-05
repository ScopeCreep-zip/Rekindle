//! Data lane task — Stream (0x02) frames + bulk decrypt + FIN lifecycle.
//!
//! select! arms:
//! - ReadSignal::Frame — inline stream frames (open/fin/ack/payload/...)
//!   + rerouted credit/backpressure frames from Control lane
//! - BulkDecrypted — rayon-decrypted chunks → the inbound transfer
//!   (`handlers::stream::transfer`) → delivery; inbound audit link
//!   forwarded to audit_merge
//! - SentChunk — our sealed bulk chunks: the packet that carried each is
//!   recorded (`DataState::sent_chunks`) and its link forwarded to
//!   audit_merge
//! - PendingFin — BulkSender signals when to emit STREAM_FIN
//! - DataCommand — resume/dedup revocations from the Control lane; the
//!   application abandoning an inbound transfer
//! - outbound_next_seq watch — FIN readiness
//!
//! FIN readiness reads from SharedAuditLinks.outbound_next_seq — published
//! by audit_merge after every outbound chain drain. No local reorder buffer.

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::v4::bulk::recv::BulkDecryptResult;
use crate::v4::bulk::SentChunkQueue;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::io::control_loop::fin::PendingFin;
use crate::v4::io::control_loop::{BulkDataSignal, ReadSignal};
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::wire::frame_kind::StreamKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

use super::state::DataState;
use super::{FrameLoop, LaneShutdown};

/// What the Data lane is told to do by others: the Control lane's revoke
/// handler, and the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataCommand {
    /// The peer revoked a transfer's resume state.
    RevokeResume(uuid::Uuid),
    /// The peer revoked a content hash from the dedup caches.
    RevokeContentHash([u8; 32]),
    /// The application no longer wants the inbound transfer on the stream:
    /// it ends as failed locally and the sender is told (STREAM_NACK,
    /// `ReceiverAbandoned`), as QUIC's STOP_SENDING.
    AbandonInbound { stream_id: u8 },
}

pub async fn run(
    mut rx: crate::v4::io::control_loop::LaneInbox,
    mut state: DataState,
    mut frame_loop: FrameLoop,
    router: Arc<dyn FrameRouter>,
    info: ConnectionInfo,
    bulk_decrypted_queue: Arc<rekindle_transport_buff::DispatchQueue<BulkDecryptResult, rekindle_transport_buff::adapters::tokio::TokioWake>>,
    sent_chunk_queue: SentChunkQueue,
    sent_chunk_wake: rekindle_transport_buff::adapters::tokio::TokioWake,
    mut pending_fin_rx: mpsc::Receiver<PendingFin>,
    mut data_command_rx: mpsc::Receiver<DataCommand>,
    bulk_data_tx: mpsc::Sender<BulkDataSignal>,
) {
    let bulk_decrypt_wake = bulk_decrypted_queue.wake_sink().clone();
    let mut outbound_seq_watch = state.audit_links.outbound_seq_watch_rx.clone();
    tracing::debug!("data lane: task started");

    loop {
        tokio::select! {
            biased;

            signal = rx.recv() => {
                match signal {
                    Some(ReadSignal::Frame(frame)) => {
                        tracing::debug!(session_seq = frame.envelope.session_seq, "data lane: inline frame received");
                        let handled = frame_loop
                            .handle_frame(frame, |parts, outbound| {
                                crate::v4::dispatch::inbound::dispatch_data(
                                    &mut state, router.as_ref(), &info, outbound, parts,
                                )
                            })
                            .await;
                        if let Err(exit) = handled {
                            tracing::debug!(?exit, "data lane: exiting");
                            break;
                        }
                        if drain_bulk_deliveries(&mut state, &bulk_data_tx).await.is_err() {
                            tracing::debug!("data lane: bulk_data_tx closed — exiting");
                            break;
                        }
                    }
                    Some(ReadSignal::Finished(outcome)) => {
                        tracing::info!(?outcome, "data lane: read task finished — shutting down");
                        break;
                    }
                    None => {
                        tracing::debug!("data lane: rx channel closed — exiting");
                        break;
                    }
                }
            }

            () = bulk_decrypt_wake.notified() => {
                while let Some((session_seq, result)) = bulk_decrypted_queue.pop() {
                    tracing::debug!(session_seq, "data lane: bulk decrypt result");
                    if handle_bulk_decrypted(&mut state, result, &frame_loop).await.is_err() {
                        tracing::debug!("data lane: bulk decrypt fatal — exiting");
                        return;
                    }
                }
                if drain_bulk_deliveries(&mut state, &bulk_data_tx).await.is_err()
                    || drain_pending_outbound(&mut state, &mut frame_loop).await.is_err()
                {
                    tracing::debug!("data lane: drain after bulk decrypt failed — exiting");
                    return;
                }
            }

            () = sent_chunk_wake.notified() => {
                while let Some((_, sent)) = sent_chunk_queue.pop() {
                    crate::v4::bulk::counters::DIAG_AUDIT_OUTBOUND_POPS
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    state.sent_chunks.insert((sent.stream_id, sent.chunk_index), sent.link.session_seq);
                    // `sent.sealing` is let go after this send: the chunk
                    // is in the sealing pipeline until its link is with
                    // the chains.
                    if frame_loop.audit_tx()
                        .send(crate::v4::io::control_loop::audit_merge::ChainInput::Outbound(sent.link))
                        .await
                        .is_err()
                    {
                        tracing::error!("data lane: audit_tx closed during sent-chunk forward");
                        return;
                    }
                }
                if emit_ready_fins(&mut state, &frame_loop).await.is_err() {
                    tracing::debug!("data lane: emit_ready_fins fatal — exiting");
                    return;
                }
            }

            Some(pf) = pending_fin_rx.recv() => {
                tracing::debug!(stream_id = pf.stream_id, chunk_count = pf.chunk_count, last_chunk_seq = pf.last_chunk_seq, "data lane: PendingFin received");
                state.pending_fins.insert(pf.stream_id, pf);
                if emit_ready_fins(&mut state, &frame_loop).await.is_err() {
                    tracing::debug!("data lane: emit_ready_fins fatal after PendingFin — exiting");
                    return;
                }
            }

            Some(command) = data_command_rx.recv() => {
                match command {
                    DataCommand::RevokeResume(transfer_id) => {
                        tracing::debug!(%transfer_id, "data lane: resume revocation applied");
                        state.resume_registry.remove(transfer_id);
                    }
                    DataCommand::RevokeContentHash(hash) => {
                        tracing::debug!(hash = %hex::encode(&hash[..8]), "data lane: content hash revocation applied");
                        state.sender_cache.remove(&hash);
                        state.receiver_cache.remove(&hash);
                    }
                    DataCommand::AbandonInbound { stream_id } => {
                        abandon_inbound(&mut state, stream_id);
                        if drain_bulk_deliveries(&mut state, &bulk_data_tx).await.is_err()
                            || drain_pending_outbound(&mut state, &mut frame_loop).await.is_err()
                        {
                            tracing::debug!("data lane: drain after abandonment failed — exiting");
                            return;
                        }
                    }
                }
            }

            Ok(()) = outbound_seq_watch.changed() => {
                outbound_seq_watch.borrow_and_update();
                if !state.pending_fins.is_empty() && emit_ready_fins(&mut state, &frame_loop).await.is_err() {
                    tracing::debug!("data lane: emit_ready_fins fatal after watch — exiting");
                    break;
                }
            }

            else => {
                tracing::debug!("data lane: all channels closed — exiting");
                break;
            }
        }
    }
    tracing::debug!("data lane: task exiting");
}

// ── Bulk decrypt handling ───────────────────────────────────────

/// Take a bulk-decrypted chunk into its inbound transfer, then chain its
/// inbound link. A chunk the transfer refuses is answered with a
/// STREAM_NACK; the session continues. The chunk's place in the decrypt
/// pipeline and its bytes in the pending-bytes budget are held until its
/// link is with the audit chains, and freed on return.
async fn handle_bulk_decrypted(
    state: &mut DataState,
    result: BulkDecryptResult,
    frame_loop: &FrameLoop,
) -> Result<(), LaneShutdown> {
    let chunk = match result {
        BulkDecryptResult::Chunk(chunk) => chunk,
        BulkDecryptResult::Fatal(e) => {
            tracing::error!(error = %e, "handle_bulk_decrypted: FATAL — session terminating");
            return Err(LaneShutdown);
        }
    };
    if chunk.kind == StreamKind::Fin {
        tracing::error!(stream_id = chunk.stream_id, "BUG: FIN frame reached bulk decrypt path — bulk_threshold too low");
        return Err(LaneShutdown);
    }
    let (stream_id, chunk_index, inbound_link) = (chunk.stream_id, chunk.chunk_index, chunk.link_input);

    let DataState { inbound, pending_bulk, pending_outbound, audit_links, config, .. } = state;
    let mut transfer = Inbound {
        transfers: inbound,
        bulk: pending_bulk,
        outbound: pending_outbound,
        inbound_link: audit_links.inbound_link.load(),
        sack_stride: config.sack_stride_chunks,
    };
    if let Err(error) = transfer.bulk_chunk(stream_id, chunk_index, chunk.plaintext, chunk.chunk_digest, inbound_link.session_seq) {
        tracing::warn!(stream_id, chunk_index, %error, "bulk chunk refused");
        transfer.outbound.extend(super::stream_nack(stream_id, chunk_index, &error));
    }
    frame_loop.audit_tx()
        .send(crate::v4::io::control_loop::audit_merge::ChainInput::Inbound(inbound_link))
        .await
        .map_err(|_| LaneShutdown)
}

/// The application abandons the inbound transfer on `stream_id`
/// (`DataCommand::AbandonInbound`).
fn abandon_inbound(state: &mut DataState, stream_id: u8) {
    let DataState { inbound, pending_bulk, pending_outbound, audit_links, config, .. } = state;
    let mut transfer = Inbound {
        transfers: inbound,
        bulk: pending_bulk,
        outbound: pending_outbound,
        inbound_link: audit_links.inbound_link.load(),
        sack_stride: config.sack_stride_chunks,
    };
    if let Err(error) = transfer.abandon(stream_id) {
        tracing::error!(stream_id, %error, "data lane: abandonment's STREAM_NACK not encoded");
    }
}

// ── FIN emission ────────────────────────────────────────────────

/// Emit STREAM_FIN for every outbound transfer whose chunks have all
/// entered the outbound audit chain, unless it was stopped (cancelled,
/// refused): then it owes none. A FIN goes on the bulk channel, after its
/// transfer's chunks; the transfer's registration ends with it.
async fn emit_ready_fins(state: &mut DataState, frame_loop: &FrameLoop) -> Result<(), LaneShutdown> {
    let chain_next = state.audit_links.outbound_next_seq.load(std::sync::atomic::Ordering::Acquire);
    let ready: Vec<u8> = state
        .pending_fins
        .iter()
        .filter(|(_, fin)| chain_next > fin.last_chunk_seq || fin.stopped.load(std::sync::atomic::Ordering::Acquire))
        .map(|(stream_id, _)| *stream_id)
        .collect();
    for stream_id in ready {
        let Some(completed) = state.pending_fins.remove(&stream_id) else { continue };
        state.outbound_in_flight.end(stream_id, &completed.stopped);
        if completed.stopped.load(std::sync::atomic::Ordering::Acquire) {
            tracing::info!(stream_id, "data lane: transfer stopped, its STREAM_FIN dropped");
            continue;
        }
        let fin = crate::v4::codec::stream::fin::StreamFinPayload {
            total_bytes: completed.total_bytes,
            fault_count: 0,
            final_content_hash: completed.content_hash,
            final_audit_link: state.audit_links.outbound_link.load(),
        };
        let frame = OutboundFrame::Data {
            stream_id,
            kind: StreamKind::Fin,
            chunk_index: completed.chunk_count,
            payload: Payload::write(|buf| crate::v4::codec::stream::fin::encode(&fin, buf)),
        };
        tracing::info!(stream_id, chunk_count = completed.chunk_count, last_chunk_seq = completed.last_chunk_seq, chain_next, "data lane: emitting STREAM_FIN");
        frame_loop.emit_after_bulk(frame, &completed.bulk_wire_tx).await?;
    }
    Ok(())
}

// ── Bulk delivery drain ─────────────────────────────────────────

async fn drain_bulk_deliveries(
    state: &mut DataState,
    bulk_data_tx: &mpsc::Sender<BulkDataSignal>,
) -> Result<(), LaneShutdown> {
    for signal in std::mem::take(&mut state.pending_bulk) {
        bulk_data_tx.send(signal).await.map_err(|_| LaneShutdown)?;
    }
    Ok(())
}

// ── Outbound wire frame drain ───────────────────────────────────

async fn drain_pending_outbound(
    state: &mut DataState,
    frame_loop: &mut FrameLoop,
) -> Result<(), LaneShutdown> {
    for frame_out in std::mem::take(&mut state.pending_outbound) {
        frame_loop.emit(frame_out).await?;
    }
    Ok(())
}
