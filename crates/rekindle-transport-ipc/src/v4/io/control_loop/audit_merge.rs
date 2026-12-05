//! Audit merge task — the one owner of a connection's two audit chains.
//!
//! Every lane sends what it chains here (`ChainInput`), with
//! `.send().await`: a dropped link stalls its chain for good. Links arrive
//! in each lane's order, not the session's; a reorder buffer per direction
//! releases them in session sequence, and the chain advances in that
//! order.
//!
//! Outbound: the chain of what this end sends. Its position is published
//! (`SharedAuditLinks`), and an AUDIT_CHECKPOINT of it is sent every
//! `CheckpointConfig::max_frames` packets or `max_interval_ms`.
//!
//! Inbound: the chain of what the peer sends, which is the peer's outbound
//! chain. The peer's checkpoints are compared with it here, at the position
//! each names; a difference ends the session (`AuditChainDivergence`). A
//! stall — links held behind a missing sequence for longer than the reorder
//! stall — asks the peer to replay the gap (AUDIT_GAP), once per stall
//! interval; the replay's links fill it.
//!
//! A key rotation re-anchors each chain at its first packet of the next
//! epoch (`audit::chain`); the Control lane announces the rotation here
//! before any such packet exists (`ChainInput::Rekey`).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use crate::v4::audit::chain::{AuditChain, LinkInput, Position, Rekey, UnannouncedEpoch};
use crate::v4::io::encode::EpochKeys;
use crate::v4::audit::checkpoint::{CheckpointConfig, CheckpointTracker};
use crate::v4::bulk::counters::BulkCounters;
use crate::v4::bulk::recv::Pipeline;
use crate::v4::clock::Instant;
use crate::v4::codec::audit::checkpoint as checkpoint_codec;
use crate::v4::codec::audit::gap as gap_codec;
use crate::v4::io::encode::FrameEncoder;
use crate::v4::io::lane_channels::LaneChannels;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::AuditKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

use super::audit_reorder::AuditReorderBuffer;
use super::shared_state::SharedAuditLinks;

/// How many of the peer's checkpoints wait for the inbound chain to reach
/// them; the oldest is dropped for a newer one.
const MAX_WAITING_CHECKPOINTS: usize = 16;

/// What the lanes send the audit chains.
pub enum ChainInput {
    /// A packet the peer sent.
    Inbound(LinkInput),
    /// A packet this end sent.
    Outbound(LinkInput),
    /// The verified packets of an AUDIT_REPLAY: those the inbound chain
    /// waits on fill its gap.
    Replayed(Arc<[LinkInput]>),
    /// A key rotation completed: each chain continues under its rekey from
    /// its first packet of the next epoch, and the encoder seals under
    /// `encoder` from here. The chains' owner installs the encoder's keys
    /// itself, in the same step as it learns of the rotation: it seals
    /// packets of its own (checkpoints, gap requests), and one sealed
    /// under the next epoch before the rotation was announced to the
    /// chain would be refused. `installed` is answered with the epoch.
    Rekey { outbound: Rekey, inbound: Rekey, encoder: EpochKeys, installed: oneshot::Sender<u8> },
    /// The peer's checkpoint: its outbound chain held `link` when every
    /// packet below `next_seq` was chained.
    PeerCheckpoint { next_seq: u64, link: [u8; 32] },
}

/// Why the chains end the session.
#[derive(Debug)]
enum ChainFailure {
    /// A packet of a key epoch no rotation announced.
    Unannounced(UnannouncedEpoch),
    /// The peer's checkpoint differs from the inbound chain.
    Divergence { next_seq: u64 },
    /// The outbound chain waits on a sequence this end never chained.
    OutboundStalled { next: u64 },
}

impl ChainFailure {
    /// What the peer is told.
    fn code(&self) -> FailureCode {
        match self {
            Self::Unannounced(_) | Self::Divergence { .. } => FailureCode::AuditChainDivergence,
            Self::OutboundStalled { .. } => FailureCode::AuditGapUnfillable,
        }
    }
}

impl std::fmt::Display for ChainFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unannounced(packet) => write!(f, "packet {} is of an unannounced key epoch", packet.session_seq),
            Self::Divergence { next_seq } => write!(f, "the peer's checkpoint at {next_seq} differs from the chain"),
            Self::OutboundStalled { next } => write!(f, "outbound sequence {next} was never chained"),
        }
    }
}

/// One direction's chain and the buffer that orders its links.
struct Ordered {
    chain: AuditChain,
    reorder: AuditReorderBuffer,
}

impl Ordered {
    /// Place `link`, arriving at `now`: chain every link now in order,
    /// calling `chained` with each one's sequence.
    fn place(&mut self, now: Instant, link: LinkInput, mut chained: impl FnMut(u64)) -> Result<(), ChainFailure> {
        let mut failed = None;
        let chain = &mut self.chain;
        self.reorder.insert_and_drain(now, link, |entry| match chain.advance(entry) {
            Ok(_) => chained(entry.session_seq),
            Err(unannounced) => failed = failed.or(Some(unannounced)),
        });
        failed.map_or(Ok(()), |unannounced| Err(ChainFailure::Unannounced(unannounced)))
    }
}

pub struct AuditMerge {
    rx: mpsc::Receiver<ChainInput>,
    outbound: Ordered,
    inbound: Ordered,
    cadence: CheckpointTracker,
    /// Our own checkpoints not yet chained: they are not what a later
    /// checkpoint is owed for.
    own_checkpoints: HashSet<u64>,
    /// The peer's checkpoints the inbound chain has not reached.
    waiting: Vec<(u64, [u8; 32])>,
    lane_channels: LaneChannels,
    encoder: Arc<FrameEncoder>,
    links: Arc<SharedAuditLinks>,
    /// The inbound bulk decrypt pipeline: what is in it is not missing.
    pipeline: Pipeline,
    /// The outbound sealing pipeline, likewise.
    sealing: Pipeline,
    counters: Arc<BulkCounters>,
}

impl AuditMerge {
    #[must_use]
    pub fn new(
        rx: mpsc::Receiver<ChainInput>,
        outbound_chain: AuditChain,
        inbound_chain: AuditChain,
        max_stall: Duration,
        checkpoints: CheckpointConfig,
        lane_channels: LaneChannels,
        encoder: Arc<FrameEncoder>,
        links: Arc<SharedAuditLinks>,
        pipeline: Pipeline,
        sealing: Pipeline,
        counters: Arc<BulkCounters>,
    ) -> Self {
        Self {
            rx,
            outbound: Ordered { chain: outbound_chain, reorder: AuditReorderBuffer::with_label("audit-merge-outbound", max_stall) },
            inbound: Ordered { chain: inbound_chain, reorder: AuditReorderBuffer::with_label("audit-merge-inbound", max_stall) },
            cadence: CheckpointTracker::new(checkpoints),
            own_checkpoints: HashSet::new(),
            waiting: Vec::new(),
            lane_channels,
            encoder,
            links,
            pipeline,
            sealing,
            counters,
        }
    }

    /// Run until every lane has ended, or the chains fail: the peer is then
    /// told why (CHANNEL_ERROR) and the task returns, which ends the
    /// session.
    pub async fn run(mut self) {
        tracing::debug!("audit_merge: task started");
        let mut tick = tokio::time::interval(self.cadence.interval().max(crate::v4::clock::GRANULARITY));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let step = tokio::select! {
                input = self.rx.recv() => match input {
                    Some(input) => self.take(input).await,
                    None => break,
                },
                _ = tick.tick() => self.on_tick().await,
            };
            if let Err(failure) = step {
                tracing::error!(%failure, "audit_merge: chain failed — session terminating");
                if let Some(frame) = OutboundFrame::channel_error(failure.code(), &failure.to_string()) {
                    self.send(frame).await;
                }
                break;
            }
        }
        tracing::debug!("audit_merge: task exiting");
    }

    /// Take one input, at the instant it is taken: read once here and
    /// passed to everything that decides on it.
    async fn take(&mut self, input: ChainInput) -> Result<(), ChainFailure> {
        let now = crate::v4::clock::now();
        match input {
            ChainInput::Outbound(link) => {
                self.place_outbound(now, link)?;
                self.checkpoint_if_due(now).await?;
                self.outbound_stall(now)
            }
            ChainInput::Inbound(link) => {
                self.place_inbound(now, link)?;
                self.ask_for_gap(now).await;
                Ok(())
            }
            ChainInput::Replayed(links) => {
                // Only a sequence the chain waits on is filled: a replayed
                // packet outside the gap is one its live frame chains.
                for link in links.iter().copied() {
                    if self.inbound.reorder.is_missing(link.session_seq) {
                        self.place_inbound(now, link)?;
                    } else {
                        tracing::warn!(session_seq = link.session_seq, "audit_merge: replayed packet outside the gap ignored");
                    }
                }
                Ok(())
            }
            ChainInput::Rekey { outbound, inbound, encoder, installed } => {
                tracing::info!(generation = outbound.generation, rotation_id = %outbound.rotation_id, "audit_merge: rotation announced");
                self.outbound.chain.announce(outbound);
                self.inbound.chain.announce(inbound);
                // The Control lane waits on this; one that has ended needs
                // no answer.
                let _ = installed.send(self.encoder.install_next_epoch(encoder));
                Ok(())
            }
            ChainInput::PeerCheckpoint { next_seq, link } => self.compare(next_seq, link),
        }
    }

    /// Whether the outbound chain waits on a sequence that is not coming.
    /// A chunk sequenced and not yet with the chains is late, not lost:
    /// only a sequence absent with nothing being sealed was never chained.
    fn outbound_stall(&mut self, now: Instant) -> Result<(), ChainFailure> {
        if !self.outbound.reorder.is_stalled(now) {
            return Ok(());
        }
        if !self.sealing.is_idle() {
            self.outbound.reorder.hold(now);
            return Ok(());
        }
        let next = self.outbound.reorder.next_expected();
        tracing::error!(
            next,
            waited = ?self.outbound.reorder.waited(now),
            held = self.outbound.reorder.held(),
            encoder_next = self.encoder.current_session_seq(),
            "audit_merge: outbound chain stalled with nothing being sealed"
        );
        Err(ChainFailure::OutboundStalled { next })
    }

    /// The chains' deadlines, judged when nothing arrives to judge them
    /// by: a checkpoint due, a stall of either chain.
    async fn on_tick(&mut self) -> Result<(), ChainFailure> {
        let now = crate::v4::clock::now();
        self.checkpoint_if_due(now).await?;
        self.outbound_stall(now)?;
        self.ask_for_gap(now).await;
        Ok(())
    }

    fn place_outbound(&mut self, now: Instant, link: LinkInput) -> Result<(), ChainFailure> {
        let (cadence, own) = (&mut self.cadence, &mut self.own_checkpoints);
        let placed = self.outbound.place(now, link, |seq| {
            if !own.remove(&seq) {
                cadence.frame_processed(now);
            }
        });
        self.links.outbound_link.store(self.outbound.chain.current_link());
        self.links.outbound_anchor.store(self.outbound.chain.anchor_record().value);
        self.links.notify_outbound_advance(self.outbound.reorder.next_expected());
        placed
    }

    fn place_inbound(&mut self, now: Instant, link: LinkInput) -> Result<(), ChainFailure> {
        let placed = self.inbound.place(now, link, |_| {});
        self.links.inbound_link.store(self.inbound.chain.current_link());
        self.links.recv_next_seq.store(self.inbound.reorder.next_expected(), std::sync::atomic::Ordering::Release);
        placed?;
        // The chain may have reached checkpoints that waited for it.
        for (next_seq, link) in std::mem::take(&mut self.waiting) {
            self.compare(next_seq, link)?;
        }
        Ok(())
    }

    /// Compare the peer's checkpoint with the inbound chain at its
    /// position.
    fn compare(&mut self, next_seq: u64, link: [u8; 32]) -> Result<(), ChainFailure> {
        match self.inbound.chain.link_at(next_seq) {
            Position::Link(ours) if ours == link => {
                self.counters.event(&self.counters.audit_checkpoints_verified);
                Ok(())
            }
            Position::Link(_) => Err(ChainFailure::Divergence { next_seq }),
            Position::Ahead => {
                if self.waiting.len() == MAX_WAITING_CHECKPOINTS {
                    let (dropped, _) = self.waiting.remove(0);
                    tracing::warn!(next_seq = dropped, "audit_merge: checkpoint not compared: the chain did not reach it in time");
                }
                self.waiting.push((next_seq, link));
                Ok(())
            }
            Position::Forgotten => {
                tracing::warn!(next_seq, chain_next = self.inbound.chain.next_seq(), "audit_merge: checkpoint not compared: older than the links kept");
                Ok(())
            }
        }
    }

    /// Send an AUDIT_CHECKPOINT of the outbound chain when one is due.
    async fn checkpoint_if_due(&mut self, now: Instant) -> Result<(), ChainFailure> {
        if !self.cadence.is_due(now) {
            return Ok(());
        }
        let chain = &self.outbound.chain;
        let checkpoint = checkpoint_codec::AuditCheckpointPayload {
            next_seq: chain.next_seq(),
            checkpoint_seq: self.cadence.checkpoint_emitted(),
            wall_clock_ns: crate::v4::clock::wall_now().as_nanos(),
            chain_link: chain.current_link(),
            anchor_link: chain.anchor_record().value,
        };
        tracing::debug!(next_seq = checkpoint.next_seq, checkpoint_seq = checkpoint.checkpoint_seq, "audit_merge: emitting checkpoint");
        let link = self
            .send(OutboundFrame::Audit {
                kind: AuditKind::Checkpoint,
                payload: Payload::write(|buf| checkpoint_codec::encode(&checkpoint, buf)),
            })
            .await;
        self.own_checkpoints.insert(link.session_seq);
        self.counters.event(&self.counters.audit_checkpoints_sent);
        self.place_outbound(now, link)
    }

    /// Ask the peer to replay the head gap of a stalled inbound chain, once
    /// per stall interval.
    async fn ask_for_gap(&mut self, now: Instant) {
        // A packet in the decrypt pipeline was received: its sequence is
        // late, not lost. Only a sequence still absent a whole stall
        // interval after the pipeline last held anything is asked for.
        if !self.pipeline.is_idle() {
            self.inbound.reorder.hold(now);
            return;
        }
        if !self.inbound.reorder.request_due(now) {
            return;
        }
        let Some(missing) = self.inbound.reorder.gap() else { return };
        tracing::info!(
            gap_start = missing.start(), gap_end = missing.end(),
            waited = ?self.inbound.reorder.waited(now),
            held = self.inbound.reorder.held(),
            "audit_merge: inbound stall — emitting AUDIT_GAP"
        );
        let gap = gap_codec::AuditGapPayload {
            gap_id: uuid::Uuid::now_v7(),
            gap_detected_ns: crate::v4::clock::wall_now().as_nanos(),
            expected_chain_link: self.inbound.chain.current_link(),
            missing,
        };
        let link = self.send(OutboundFrame::Audit { kind: AuditKind::Gap, payload: Payload::write(|buf| gap_codec::encode(&gap, buf)) }).await;
        if let Err(failure) = self.place_outbound(now, link) {
            // The next outbound link reports it.
            tracing::error!(%failure, "audit_merge: AUDIT_GAP not chained");
        }
    }

    /// Seal `frame` and hand its packet to the write task; its link, for
    /// the outbound chain.
    async fn send(&self, frame: OutboundFrame) -> LinkInput {
        let encoded = self.encoder.encode(frame);
        let (lane, link) = (encoded.lane, encoded.link);
        if self.lane_channels.send_with_retry(lane, encoded.into_wire_bytes()).await.is_err() {
            tracing::debug!(session_seq = link.session_seq, "audit_merge: write task has ended, frame not sent");
        }
        link
    }
}
