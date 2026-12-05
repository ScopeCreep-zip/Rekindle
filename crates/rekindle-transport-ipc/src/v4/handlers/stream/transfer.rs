//! Inbound transfer steps shared by the STREAM handlers (OPEN, RESUME,
//! PAYLOAD, FAULT, FIN) and the Data lane's bulk path: open a transfer,
//! take a chunk, and after each, acknowledge progress (STREAM_SACK) and
//! end the transfer once it settles (`stream::inbound`): STREAM_ACK with
//! the inbound audit link and the application's completion, or the
//! application's failure and a STREAM_NACK.
//!
//! Everything the application is told of an inbound transfer goes through
//! one queue, in order ([`BulkDataSignal`]): its chunks in index order,
//! then its one end. Nothing here calls the application directly: an end
//! told ahead of the queue would reach it before the chunks still queued.
//!
//! A chunk the transfer refuses is answered here, once for every path: a
//! duplicate is dropped (the sender sent it twice; the transfer is intact);
//! any other refusal (beyond the window, too many chunks ahead of the OPEN)
//! means the transfer cannot complete, so it ends as failed and the
//! sender is told with a STREAM_NACK.

use crate::v4::codec::stream::{ack as ack_codec, sack as sack_codec};
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::BulkDataSignal;
use crate::v4::io::lane_channels::PlaintextBuf;
use crate::v4::stream::inbound::{Closed, Expectation, InboundTransfers, Settlement};
use crate::v4::stream::reassembler::{ChunkRefused, Progress};
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::StreamKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

/// What the inbound transfer steps act on.
pub struct Inbound<'a> {
    pub transfers: &'a mut InboundTransfers,
    /// For the application's bulk channel: chunks in index order per
    /// stream, then each transfer's one end.
    pub bulk: &'a mut Vec<BulkDataSignal>,
    pub outbound: &'a mut Vec<OutboundFrame>,
    /// The inbound audit chain's current link, carried by STREAM_ACK.
    pub inbound_link: [u8; 32],
    /// Delivered chunks between STREAM_SACKs.
    pub sack_stride: u32,
}

impl Inbound<'_> {
    /// Open `transfer_id` on `stream_id`, continuing from `from`, by the
    /// OPEN or RESUME sent at `session_seq`.
    ///
    /// # Errors
    ///
    /// `StreamAlreadyOpen` when an inbound transfer is open on the stream.
    pub fn begin(
        &mut self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        from: Progress,
        expected: Option<Expectation>,
        session_seq: u64,
    ) -> Result<(), HandlerError> {
        if self.transfers.is_open(stream_id) {
            return Err(HandlerError::StreamAlreadyOpen(stream_id));
        }
        match self.transfers.open(stream_id, transfer_id, from, expected, session_seq) {
            Ok(delivered) => self.deliver(stream_id, delivered),
            Err(refused) => return self.refuse(stream_id, refused),
        }
        self.progress(stream_id)
    }

    /// Take an inline chunk (STREAM_PAYLOAD, STREAM_FAULT) sent at
    /// `session_seq`: the same path as a bulk chunk, its digest taken here.
    ///
    /// # Errors
    ///
    /// Encoding the STREAM_SACK it makes due.
    pub fn chunk(&mut self, stream_id: u8, chunk_index: u32, data: PlaintextBuf, session_seq: u64) -> Result<(), HandlerError> {
        let digest = *blake3::hash(&data).as_bytes();
        self.bulk_chunk(stream_id, chunk_index, data, digest, session_seq)
    }

    /// Take a chunk sent at `session_seq`. With no transfer open on its
    /// stream it is held: it overtook its OPEN, or it is a late chunk of an
    /// ended transfer, which the next OPEN's fence drops.
    ///
    /// # Errors
    ///
    /// Encoding the STREAM_SACK it makes due.
    pub fn bulk_chunk(
        &mut self,
        stream_id: u8,
        chunk_index: u32,
        data: PlaintextBuf,
        digest: [u8; 32],
        session_seq: u64,
    ) -> Result<(), HandlerError> {
        match self.transfers.insert(stream_id, chunk_index, data, digest, session_seq) {
            Ok(delivered) => self.deliver(stream_id, delivered),
            Err(refused) => return self.refuse(stream_id, refused),
        }
        self.progress(stream_id)
    }

    /// Set what `stream_id`'s completion must prove (STREAM_FIN sent at
    /// `session_seq`), then settle it if every chunk is already in. A FIN
    /// for a stream with no transfer open is a late frame of an ended
    /// transfer, and is dropped.
    ///
    /// # Errors
    ///
    /// Encoding the frames the transfer's end answers with.
    pub fn expect(&mut self, stream_id: u8, expected: Expectation, session_seq: u64) -> Result<(), HandlerError> {
        match self.transfers.expect(stream_id, expected, session_seq) {
            Ok(true) => {}
            Ok(false) => {
                tracing::debug!(stream_id, "STREAM_FIN for no open transfer: a late frame of an ended one, dropped");
                return Ok(());
            }
            Err(refused) => return self.refuse(stream_id, refused),
        }
        self.progress(stream_id)
    }

    /// The sender ended the inbound transfer on `stream_id` (STREAM_CANCEL,
    /// STREAM_RESET): it ends as failed for the application with `reason`;
    /// what it held, for a resume. `None` when no transfer is open on it.
    pub fn ended_by_sender(&mut self, stream_id: u8, reason: &'static str) -> Option<Closed> {
        let closed = self.transfers.close(stream_id)?;
        tracing::info!(stream_id, transfer_id = %closed.transfer_id, reason, "inbound transfer: ended by its sender");
        self.fail(stream_id, closed.transfer_id, reason);
        Some(closed)
    }

    /// The application abandons the inbound transfer on `stream_id`: it ends
    /// as failed, its held chunks are dropped, and the sender is told
    /// (STREAM_NACK, `ReceiverAbandoned`). Nothing to do when no transfer is
    /// open on the stream.
    ///
    /// # Errors
    ///
    /// Encoding the STREAM_NACK.
    pub fn abandon(&mut self, stream_id: u8) -> Result<(), HandlerError> {
        let Some(closed) = self.transfers.close(stream_id) else {
            return Ok(());
        };
        tracing::info!(stream_id, transfer_id = %closed.transfer_id, "inbound transfer: abandoned by the application");
        self.fail(stream_id, closed.transfer_id, "abandoned by the receiver");
        self.nack(stream_id, 0, FailureCode::ReceiverAbandoned, "abandoned by the receiver".to_owned())
    }

    fn deliver(&mut self, stream_id: u8, delivered: Vec<(u32, PlaintextBuf)>) {
        self.bulk.extend(
            delivered.into_iter().map(|(chunk_index, data)| BulkDataSignal::Chunk { stream_id, chunk_index, data }),
        );
    }

    /// End `transfer_id` as failed for the application: its end, after
    /// whatever of it is queued.
    fn fail(&mut self, stream_id: u8, transfer_id: uuid::Uuid, reason: &'static str) {
        self.bulk.push(BulkDataSignal::Failed { stream_id, transfer_id, reason });
    }

    /// Answer a chunk (or an end statement) the transfer refused.
    fn refuse(&mut self, stream_id: u8, refused: ChunkRefused) -> Result<(), HandlerError> {
        let code = match refused {
            ChunkRefused::Duplicate { chunk_index } => {
                tracing::debug!(stream_id, chunk_index, "inbound transfer: duplicate chunk dropped");
                return Ok(());
            }
            ChunkRefused::Stale { chunk_index } => {
                tracing::debug!(stream_id, chunk_index, "inbound transfer: chunk of an earlier transfer dropped");
                return Ok(());
            }
            // The sender ran past the receiver's window or the OPEN it owes.
            ChunkRefused::OutsideWindow { .. } | ChunkRefused::EarlyOverflow { .. } => FailureCode::BackpressureExhausted,
            // The sender broke the transfer's stated end.
            ChunkRefused::BeyondEnd { .. } | ChunkRefused::EndChanged { .. } => FailureCode::FrameMalformed,
        };
        let chunk_index = refused.chunk_index();
        tracing::warn!(stream_id, ?refused, "inbound transfer: chunk refused, transfer failed");
        if let Some(closed) = self.transfers.close(stream_id) {
            self.fail(stream_id, closed.transfer_id, "chunk refused");
        }
        self.nack(stream_id, chunk_index, code, format!("{refused:?}"))
    }

    fn nack(&mut self, stream_id: u8, chunk_index: u32, reason_code: FailureCode, detail: String) -> Result<(), HandlerError> {
        self.outbound.push(OutboundFrame::stream_nack(stream_id, chunk_index, reason_code, detail)?);
        Ok(())
    }

    /// Acknowledge delivered chunks when a STREAM_SACK is due, then end
    /// the transfer if it has settled.
    fn progress(&mut self, stream_id: u8) -> Result<(), HandlerError> {
        if let Some(due) = self.transfers.acknowledgement_due(stream_id, self.sack_stride) {
            let sack = sack_codec::StreamSackPayload {
                transfer_id: due.transfer_id,
                cumulative_through: due.cumulative_through,
                sack_bitmap: &due.bitmap,
            };
            self.outbound.push(OutboundFrame::Data {
                stream_id,
                kind: StreamKind::Sack,
                chunk_index: due.cumulative_through,
                payload: Payload::try_write(|buf| sack_codec::encode(&sack, buf))?,
            });
        }
        match self.transfers.settle(stream_id) {
            None => Ok(()),
            Some(Settlement::Completed { transfer_id, total_bytes, total_chunks }) => {
                tracing::debug!(stream_id, %transfer_id, total_bytes, total_chunks, "inbound transfer: complete");
                let ack = ack_codec::StreamAckPayload {
                    transfer_id,
                    ack_byte_count: total_bytes,
                    ack_chunk_count: total_chunks,
                    audit_link: self.inbound_link,
                };
                self.outbound.push(OutboundFrame::Data {
                    stream_id,
                    kind: StreamKind::Ack,
                    chunk_index: total_chunks,
                    payload: Payload::write(|buf| ack_codec::encode(&ack, buf)),
                });
                self.bulk.push(BulkDataSignal::Complete { stream_id, transfer_id, total_bytes, total_chunks });
                Ok(())
            }
            Some(Settlement::Failed { transfer_id, reason }) => {
                tracing::error!(stream_id, %transfer_id, reason, "inbound transfer: failed");
                self.fail(stream_id, transfer_id, reason);
                self.nack(stream_id, 0, FailureCode::ContentHashMismatch, reason.to_owned())
            }
        }
    }
}
