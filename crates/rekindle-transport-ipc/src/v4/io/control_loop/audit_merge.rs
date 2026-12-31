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
//! chain. What the peer states of either chain (`ChainInput::PeerStates`:
//! its checkpoints of what it sends, its STREAM_ACKs of what it receives;
//! `ChainInput::PeerGap`: its chain of what this end sends, below the gap
//! it asks to have filled) is compared here with this end's chain of that
//! direction, at the position stated; a difference ends the session
//! (`AuditChainDivergence`). A
//! stall — links held behind a missing sequence for longer than the reorder
//! stall — asks the peer to replay the gap (AUDIT_GAP), once per stall
//! interval; the replay's links fill it.
//!
//! A key rotation re-anchors each chain at its first packet of the next
//! epoch (`audit::chain`); the Control lane announces the rotation here
//! before any such packet exists (`ChainInput::Rekey`).
//!
//! The chains send packets of their own (checkpoints, gap requests,
//! replays, queries) only while the session is established
//! (`AuditMerge::originate`). A closing end sends what its close needs
//! and nothing else: the peer refuses everything but a checkpoint from
//! then on, and may be gone before a packet sent to it is written. What
//! arrives is chained and compared to the last.

use std::collections::HashSet;
use std::sync::Arc;

use tokio::sync::{mpsc, oneshot};

use crate::v4::audit::chain::{AuditChain, LinkInput, Position, Rekey, Statement, UnannouncedEpoch};
use crate::v4::io::encode::EpochKeys;
use crate::v4::audit::checkpoint::CheckpointTracker;
use crate::v4::bulk::counters::BulkCounters;
use crate::v4::bulk::recv::Pipeline;
use crate::v4::clock::Instant;
use crate::v4::codec::audit::checkpoint as checkpoint_codec;
use crate::v4::audit::gap::Gap;
use crate::v4::audit::replay::Sent;
use crate::v4::config::SessionConfig;
use crate::v4::codec::audit::gap as gap_codec;
use crate::v4::codec::audit::replay as replay_codec;
use crate::v4::io::encode::FrameEncoder;
use crate::v4::io::lane_channels::LaneChannels;
use crate::v4::session::state::SessionState;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::AuditKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

use super::audit_reorder::AuditReorderBuffer;
use super::shared_state::{SessionStateHandle, SharedAuditLinks};

/// How many of the peer's checkpoints wait for the inbound chain to reach
/// them; the oldest is dropped for a newer one.
const MAX_WAITING_CHECKPOINTS: usize = 16;

/// What the lanes send the audit chains.
pub enum ChainInput {
    /// A packet the peer sent.
    Inbound(LinkInput),
    /// A packet this end sent.
    Outbound(LinkInput),
    /// The link inputs of an AUDIT_REPLAY: those the inbound chain waits
    /// on fill its gap.
    Replayed(Vec<LinkInput>),
    /// The peer's AUDIT_GAP: what it states of its chain of what this end
    /// sends, compared as every statement is, and the sequences of this
    /// end's that chain waits on, answered with their link inputs
    /// (AUDIT_REPLAY).
    PeerGap { stated: Statement, gap: Gap },
    /// The peer reports every sequence of this end's below `below`
    /// chained (PING, PONG): no gap of its will name one.
    PeerChained { below: u64 },
    /// A key rotation completed: each chain continues under its rekey from
    /// its first packet of the next epoch, and the encoder seals under
    /// `encoder` from here. The chains' owner installs the encoder's keys
    /// itself, in the same step as it learns of the rotation: it seals
    /// packets of its own (checkpoints, gap requests), and one sealed
    /// under the next epoch before the rotation was announced to the
    /// chain would be refused. `installed` is answered with the epoch.
    Rekey { outbound: Rekey, inbound: Rekey, encoder: EpochKeys, installed: oneshot::Sender<u8> },
    /// What the peer states of the chain of one direction (an
    /// AUDIT_CHECKPOINT of what it sends, a STREAM_ACK of what it
    /// receives): compared with this end's chain of that
    /// direction, at the position stated.
    PeerStates { of: Direction, statement: Statement },
    /// The peer asks for a checkpoint now (AUDIT_QUERY).
    CheckpointAsked,
}

/// One of a session's two chains, named from this end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// What the peer sends and this end receives.
    Inbound,
    /// What this end sends and the peer receives.
    Outbound,
}

/// Why the chains end the session.
#[derive(Debug)]
enum ChainFailure {
    /// A packet of a key epoch no rotation announced.
    Unannounced(UnannouncedEpoch),
    /// What the peer states of a chain differs from this end's.
    Divergence { of: Direction, next_seq: u64 },
    /// The outbound chain waits on a sequence this end never chained.
    OutboundStalled { next: u64 },
    /// The peer's gap names `missing` sequences this end cannot replay:
    /// their link inputs are no longer kept, or they were never sent. Its
    /// chain can never be completed.
    GapUnfillable { missing: usize },
    /// A packet of the chains' own (a checkpoint, a gap request) was not
    /// handed to the write task. Its sequence is taken, so the outbound
    /// chain can never pass it.
    NotSent(super::lane::LaneShutdown),
}

impl std::fmt::Display for ChainFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unannounced(packet) => write!(f, "packet {} is of an unannounced key epoch", packet.session_seq),
            Self::Divergence { of, next_seq } => write!(f, "what the peer states of the {of:?} chain at {next_seq} differs from it"),
            Self::OutboundStalled { next } => write!(f, "outbound sequence {next} was never chained"),
            Self::GapUnfillable { missing } => write!(f, "{missing} sequences of the peer's gap cannot be replayed"),
            Self::NotSent(shutdown) => write!(f, "a packet of the chains' own was not sent: {shutdown:?}"),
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
    /// calling `chained` with each.
    fn place(&mut self, now: Instant, link: LinkInput, mut chained: impl FnMut(LinkInput)) -> Result<(), ChainFailure> {
        let mut failed = None;
        let chain = &mut self.chain;
        self.reorder.insert_and_drain(now, link, |entry| match chain.advance(entry) {
            Ok(_) => chained(entry),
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
    /// The peer's statements of positions this end's chain has not
    /// reached.
    waiting: Vec<(Direction, Statement)>,
    /// The outbound chain's link inputs the peer may still ask for
    /// (`audit::replay`).
    sent: Sent,
    /// The session's state, which the Control lane writes: the chains
    /// send packets of their own only while it is established.
    session: SessionStateHandle,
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
        config: &SessionConfig,
        session: SessionStateHandle,
        lane_channels: LaneChannels,
        encoder: Arc<FrameEncoder>,
        links: Arc<SharedAuditLinks>,
        pipeline: Pipeline,
        sealing: Pipeline,
        counters: Arc<BulkCounters>,
    ) -> Self {
        let (max_stall, memory) = (config.deadlines.reorder_stall, &config.audit_memory);
        Self {
            rx,
            // What this end holds of its own packets is what its sealing
            // workers finish out of order, a few packets; one not held
            // could be had from nowhere. So it is not limited here.
            outbound: Ordered { chain: outbound_chain, reorder: AuditReorderBuffer::with_label("audit-merge-outbound", max_stall) },
            // One of the peer's not held is asked for again.
            inbound: Ordered {
                chain: inbound_chain,
                reorder: AuditReorderBuffer::with_label("audit-merge-inbound", max_stall).within(memory),
            },
            cadence: CheckpointTracker::new(config.checkpoint_config),
            own_checkpoints: HashSet::new(),
            waiting: Vec::new(),
            sent: Sent::new(memory),
            session,
            lane_channels,
            encoder,
            links,
            pipeline,
            sealing,
            counters,
        }
    }

    /// Run until every lane has ended, or the chains fail: the peer is then
    /// told why (CHANNEL_ERROR) and the task returns the failure as the
    /// reason the session ends (`lane::LaneEnd`), which this end's
    /// application is told too. A packet of the chains' own that the write
    /// task did not take ends the session as a lane's does
    /// (`LaneShutdown::outcome`).
    pub async fn run(mut self) -> super::lane::LaneEnd {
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
                tracing::debug!("audit_merge: task exiting");
                let detail = failure.to_string();
                return Some(match failure {
                    ChainFailure::NotSent(shutdown) => shutdown.outcome(),
                    ChainFailure::Unannounced(_) | ChainFailure::Divergence { .. } => {
                        self.fatal(FailureCode::AuditChainDivergence, detail).await
                    }
                    ChainFailure::OutboundStalled { .. } | ChainFailure::GapUnfillable { .. } => {
                        self.fatal(FailureCode::AuditGapUnfillable, detail).await
                    }
                });
            }
        }
        tracing::debug!("audit_merge: task exiting");
        None
    }

    /// End the session for a failure of the chains: the peer is told
    /// (CHANNEL_ERROR), and this end's outcome is the same failure.
    async fn fatal(&self, code: FailureCode, detail: String) -> crate::v4::io::read_task::SessionOutcome {
        if let Err(unsent) = self.send(OutboundFrame::channel_error(code, None, &detail)).await {
            tracing::debug!(%unsent, "audit_merge: CHANNEL_ERROR not sent");
        }
        crate::v4::io::read_task::SessionOutcome::HandlerFatal { code, detail }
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
                self.ask_for_gap(now).await
            }
            ChainInput::Replayed(links) => {
                // Only a sequence the chain waits on is filled: a replayed
                // link outside the gap is one its live frame chains.
                let mut filled = false;
                for link in links {
                    if self.inbound.reorder.is_missing(link.session_seq) {
                        self.place_inbound(now, link)?;
                        filled = true;
                    } else {
                        tracing::warn!(session_seq = link.session_seq, "audit_merge: replayed link outside the gap ignored");
                    }
                }
                // What was filled is the peer's word: its statement of the
                // chain, asked for now, is what shows the word true.
                if filled {
                    if let Some(link) = self.originate(OutboundFrame::audit_query()).await? {
                        self.place_outbound(now, link)?;
                    }
                }
                Ok(())
            }
            ChainInput::PeerGap { stated, gap } => {
                // A gap lies below a packet its sender holds: one naming a
                // sequence this end has not sent names no packet at all.
                let sent_below = self.encoder.current_session_seq();
                let never_sent = gap.seqs().filter(|seq| *seq >= sent_below).count();
                if never_sent > 0 {
                    return Err(ChainFailure::GapUnfillable { missing: never_sent });
                }
                // The peer's chain below the gap is this end's outbound
                // chain there: a chain that already differs is not
                // repaired by what follows the difference.
                self.compare(Direction::Outbound, stated)?;
                let links = self.sent.replay(gap).map_err(|unfillable| {
                    ChainFailure::GapUnfillable { missing: unfillable.missing_seqs.len() }
                })?;
                tracing::info!(gap_start = gap.start(), gap_end = gap.end(), replayed = links.len(), "audit_merge: answering the peer's gap");
                let payload = Payload::try_write(|buf| replay_codec::encode(&links, buf))
                    .expect("a gap's links number at most MAX_GAP_SEQS, which a u32 counts");
                match self.originate(OutboundFrame::Audit { kind: AuditKind::Replay, payload }).await? {
                    Some(link) => self.place_outbound(now, link),
                    None => Ok(()),
                }
            }
            ChainInput::PeerChained { below } => {
                self.sent.release_below(below);
                self.outbound.chain.settled(below);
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
            ChainInput::PeerStates { of, statement } => self.compare(of, statement),
            ChainInput::CheckpointAsked => self.checkpoint(now).await,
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
        self.ask_for_gap(now).await
    }

    fn place_outbound(&mut self, now: Instant, link: LinkInput) -> Result<(), ChainFailure> {
        let (cadence, own, sent) = (&mut self.cadence, &mut self.own_checkpoints, &mut self.sent);
        let placed = self.outbound.place(now, link, |chained| {
            sent.chained(chained);
            if !own.remove(&chained.session_seq) {
                cadence.frame_processed(now);
            }
        });
        self.links.outbound.store(self.outbound.chain.statement());
        placed?;
        self.compare_waiting(Direction::Outbound)
    }

    fn place_inbound(&mut self, now: Instant, link: LinkInput) -> Result<(), ChainFailure> {
        let placed = self.inbound.place(now, link, |_| {});
        self.links.inbound.store(self.inbound.chain.statement());
        self.links.recv_next_seq.store(self.inbound.reorder.next_expected(), std::sync::atomic::Ordering::Release);
        placed?;
        self.compare_waiting(Direction::Inbound)
    }

    /// The chain `of` advanced: it may have reached statements that
    /// waited for it.
    fn compare_waiting(&mut self, of: Direction) -> Result<(), ChainFailure> {
        if !self.waiting.iter().any(|(waiting_on, _)| *waiting_on == of) {
            return Ok(());
        }
        for (waiting_on, statement) in std::mem::take(&mut self.waiting) {
            if waiting_on == of {
                self.compare(of, statement)?;
            } else {
                self.waiting.push((waiting_on, statement));
            }
        }
        Ok(())
    }

    /// Compare what the peer states of the chain `of` with this end's, at
    /// the position stated. The one comparison of the two ends' chains,
    /// whatever frame carried the statement.
    fn compare(&mut self, of: Direction, statement: Statement) -> Result<(), ChainFailure> {
        let chain = match of {
            Direction::Inbound => &mut self.inbound.chain,
            Direction::Outbound => &mut self.outbound.chain,
        };
        let next_seq = statement.next_seq;
        match chain.link_at(next_seq) {
            Position::Link(ours) if ours == statement.link => {
                // The peer states what it sends in checkpoints alone, each
                // at or beyond the one before. What it receives it states
                // from several lanes, in no one order: `PeerChained` says
                // when those are past.
                if of == Direction::Inbound {
                    chain.settled(next_seq);
                }
                self.counters.event(&self.counters.audit_checkpoints_verified);
                Ok(())
            }
            Position::Link(_) => Err(ChainFailure::Divergence { of, next_seq }),
            Position::Ahead => {
                if self.waiting.len() == MAX_WAITING_CHECKPOINTS {
                    let (dropped_of, dropped) = self.waiting.remove(0);
                    tracing::warn!(of = ?dropped_of, next_seq = dropped.next_seq, "audit_merge: statement not compared: the chain did not reach it in time");
                }
                self.waiting.push((of, statement));
                Ok(())
            }
            Position::Forgotten => {
                tracing::warn!(?of, next_seq, chain_next = chain.next_seq(), "audit_merge: statement not compared: older than the links kept");
                Ok(())
            }
        }
    }

    /// Send an AUDIT_CHECKPOINT of the outbound chain when one is due.
    async fn checkpoint_if_due(&mut self, now: Instant) -> Result<(), ChainFailure> {
        if self.cadence.is_due(now) { self.checkpoint(now).await } else { Ok(()) }
    }

    /// Send an AUDIT_CHECKPOINT of the outbound chain.
    async fn checkpoint(&mut self, now: Instant) -> Result<(), ChainFailure> {
        let stated = self.outbound.chain.statement();
        let checkpoint = OutboundFrame::Audit {
            kind: AuditKind::Checkpoint,
            payload: Payload::write(|buf| checkpoint_codec::encode(stated, buf)),
        };
        let Some(link) = self.originate(checkpoint).await? else { return Ok(()) };
        tracing::debug!(next_seq = stated.next_seq, "audit_merge: checkpoint emitted");
        self.cadence.checkpoint_emitted();
        self.own_checkpoints.insert(link.session_seq);
        self.counters.event(&self.counters.audit_checkpoints_sent);
        self.place_outbound(now, link)
    }

    /// Ask the peer to replay the head gap of a stalled inbound chain, once
    /// per stall interval.
    async fn ask_for_gap(&mut self, now: Instant) -> Result<(), ChainFailure> {
        // A packet in the decrypt pipeline was received: its sequence is
        // late, not lost. Only a sequence still absent a whole stall
        // interval after the pipeline last held anything is asked for.
        if !self.pipeline.is_idle() {
            self.inbound.reorder.hold(now);
            return Ok(());
        }
        if !self.inbound.reorder.request_due(now) {
            return Ok(());
        }
        let Some(gap) = self.inbound.reorder.gap() else { return Ok(()) };
        tracing::info!(
            gap_start = gap.start(), gap_end = gap.end(),
            waited = ?self.inbound.reorder.waited(now),
            held = self.inbound.reorder.held(),
            "audit_merge: inbound stall — emitting AUDIT_GAP"
        );
        // The chain is chained to its current link below the sequence it
        // waits on, which is where the gap starts: the request states it.
        debug_assert_eq!(gap.start(), self.inbound.chain.next_seq(), "a chain waits on the sequence after the last it chained");
        let asked = gap_codec::AuditGapPayload { link: self.inbound.chain.current_link(), gap };
        let asking = OutboundFrame::Audit { kind: AuditKind::Gap, payload: Payload::write(|buf| gap_codec::encode(&asked, buf)) };
        match self.originate(asking).await? {
            Some(link) => self.place_outbound(now, link),
            None => Ok(()),
        }
    }

    /// Send a packet of the chains' own, `frame`, while the session is
    /// established; its link, for the outbound chain. `None`, and nothing
    /// sealed or sent, once the session is closing (the module's last
    /// paragraph): no sequence is taken, so the outbound chain waits on
    /// nothing.
    ///
    /// The Control lane may begin the close between this look at the
    /// session's state and the write: a packet sent in that window is one
    /// the peer still takes (a checkpoint) or refuses by name, and a write
    /// of it to a peer already gone ends the session as the close it is
    /// (`lane::control`).
    async fn originate(&self, frame: OutboundFrame) -> Result<Option<LinkInput>, ChainFailure> {
        let session_state = self.session.read().session_state;
        if session_state != SessionState::Established {
            tracing::trace!(?session_state, "audit_merge: nothing of the chains' own is sent by a session not established");
            return Ok(None);
        }
        self.send(frame).await.map(Some)
    }

    /// Seal `frame` and hand its packet to the write task; its link, for
    /// the outbound chain.
    ///
    /// # Errors
    ///
    /// `NotSent` when the write task has ended, or took nothing from the
    /// frame's lane within the send stall deadline.
    async fn send(&self, frame: OutboundFrame) -> Result<LinkInput, ChainFailure> {
        let encoded = self.encoder.encode(frame);
        let (lane, link) = (encoded.lane, encoded.link);
        let packet = crate::v4::io::lane_channels::Sealed::of_lane(encoded.into_wire_bytes());
        match self.lane_channels.send_when_room(lane, packet).await {
            Ok(()) => Ok(link),
            Err(error) => {
                tracing::debug!(session_seq = link.session_seq, ?error, "audit_merge: frame not handed to the write task");
                Err(ChainFailure::NotSent(super::lane::LaneShutdown::of_send(&error, lane)))
            }
        }
    }
}
