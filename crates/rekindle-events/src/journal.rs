//! The host's one event journal (plan D21, D3.2).
//!
//! Every `SubscriptionEvent` the host publishes is appended under a
//! [`Cursor`] and sent to the live subscribers. An unlock and a lock each
//! begin a new epoch, which the node's time authority gives: the ring is emptied (one identity's events never
//! replay into another session) and every live subscriber is told
//! [`StreamFrame::InvalidSession`].
//!
//! A subscription is taken under the journal's lock, which `publish` holds
//! while it appends and sends, so the replay and the live stream neither
//! overlap nor leave a gap. Every queue is bounded: a subscriber that falls
//! more than the live capacity behind is sent `InvalidSession` and its
//! stream ends, so it reloads instead of silently missing events.
//!
//! Some events are the session's state, not only news: a security alert an
//! unlock raises (keys not in locked memory, the panic shortcut not
//! registered, a broken audit chain) holds for as long as the session does,
//! and it is raised before any frontend has connected. Those are published
//! *standing* ([`SessionJournal::publish_standing`]): journaled and sent like
//! any event, and also kept for the epoch, so a subscriber that connects
//! later ([`SessionJournal::connect`], [`SessionJournal::standing`]) is
//! handed them first, as a snapshot, then the live stream.

use std::collections::{HashSet, VecDeque};

use parking_lot::RwLock;
use rekindle_types::epoch::Epoch;
use rekindle_types::subscription_events::{
    Cursor, NotificationEvent, Sequenced, StopReason, StreamFrame, SubscriptionEvent,
};
use tokio::sync::{broadcast, mpsc, watch};

mod presentation;
pub use presentation::{FrontendReceipt, PresentingStream};
use presentation::{LivePresentation, PresentingFrame};

/// How many events a reconnecting subscriber can catch up on.
pub const RING_CAPACITY: usize = 10_000;

/// How far a live subscriber may fall behind before it must reload.
pub const LIVE_CAPACITY: usize = 4_096;

struct Ring {
    epoch: Epoch,
    /// The sequence number the next event gets.
    next: u64,
    events: VecDeque<Sequenced>,
    /// This session's standing events, oldest first, with their cursors.
    standing: Vec<Standing>,
    unread_alert: bool,
    unpresented: HashSet<u64>,
    presenters: Vec<mpsc::Sender<PresentingFrame>>,
}

/// One standing event. A keyed one is a piece of the session's current
/// state ([`SessionJournal::publish_state`]): publishing under its key again
/// replaces it, so the snapshot holds the latest value, never a history.
#[derive(Clone)]
struct Standing {
    key: Option<String>,
    sequenced: Sequenced,
}

impl Ring {
    /// Give `event` the next cursor and keep it for replay.
    fn append(&mut self, event: SubscriptionEvent, capacity: usize) -> Sequenced {
        let cursor = Cursor {
            epoch: self.epoch,
            seq: self.next,
        };
        self.next += 1;
        if self.events.len() >= capacity {
            if let Some(oldest) = self.events.pop_front() {
                self.unpresented.remove(&oldest.cursor.seq);
            }
        }
        let sequenced = Sequenced { cursor, event };
        self.events.push_back(sequenced.clone());
        sequenced
    }
}

#[derive(Clone)]
struct Observation {
    frame: StreamFrame,
    presented: Option<watch::Receiver<Option<bool>>>,
}

impl Observation {
    fn ordinary(frame: StreamFrame) -> Self {
        Self {
            frame,
            presented: None,
        }
    }
}

/// The host's journal. One per host; its epoch changes with each unlock.
pub struct SessionJournal {
    ring: RwLock<Ring>,
    live: broadcast::Sender<Observation>,
    internal: broadcast::Sender<Observation>,
    direct: broadcast::Sender<Observation>,
    live_capacity: usize,
    capacity: usize,
    /// Set by [`SessionJournal::close`]: the stop frame goes out once.
    closed: std::sync::atomic::AtomicBool,
}

impl SessionJournal {
    /// The host's journal at the standard capacities, in `epoch` until the
    /// first [`SessionJournal::begin`].
    #[must_use]
    pub fn starting(epoch: Epoch) -> Self {
        Self::new(RING_CAPACITY, LIVE_CAPACITY, epoch)
    }

    /// A journal in `epoch` keeping `capacity` events for replay, whose live
    /// subscribers may fall `live_capacity` frames behind.
    #[must_use]
    pub fn new(capacity: usize, live_capacity: usize, epoch: Epoch) -> Self {
        Self {
            ring: RwLock::new(Ring {
                epoch,
                next: 1,
                events: VecDeque::with_capacity(capacity.min(1024)),
                standing: Vec::new(),
                unread_alert: false,
                unpresented: HashSet::new(),
                presenters: Vec::new(),
            }),
            live: broadcast::channel(live_capacity).0,
            internal: broadcast::channel(live_capacity).0,
            direct: broadcast::channel(live_capacity).0,
            live_capacity,
            capacity,
            closed: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// The host is stopping: send [`StreamFrame::HostStopping`] to every
    /// live subscriber, once (later calls send nothing). It is not
    /// journaled, so no replay carries it (plan E7.1).
    pub fn close(&self, reason: StopReason) {
        if self.closed.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return;
        }
        // No subscriber is not an error.
        self.broadcast(&mut self.ring.write(), StreamFrame::HostStopping { reason });
    }

    /// Begin a new session (unlock and lock) in `epoch`: the ring and the
    /// standing events emptied, and every live subscriber told its cursor is
    /// no longer valid.
    pub fn begin(&self, epoch: Epoch) {
        let mut ring = self.ring.write();
        ring.standing.clear();
        ring.unread_alert = false;
        Self::enter(&mut ring, epoch);
        // No subscriber is not an error.
        self.broadcast(&mut ring, StreamFrame::InvalidSession);
    }

    /// Events were lost before the journal saw them (the transport's
    /// broadcast lagged): `epoch` begins within the same session. The ring is
    /// emptied but the standing events stay, given cursors in the new epoch,
    /// so every subscriber that reloads is handed them again.
    pub fn resync(&self, epoch: Epoch) {
        let mut ring = self.ring.write();
        let standing = std::mem::take(&mut ring.standing);
        Self::enter(&mut ring, epoch);
        for kept in standing {
            let sequenced = ring.append(kept.sequenced.event, self.capacity);
            ring.standing.push(Standing {
                key: kept.key,
                sequenced,
            });
        }
        // No subscriber is not an error.
        self.broadcast(&mut ring, StreamFrame::InvalidSession);
    }

    /// Forget every event kept, standing ones too, and tell every live
    /// subscriber to reload: a session ended and no other can begin.
    pub fn clear(&self) {
        let mut ring = self.ring.write();
        ring.standing.clear();
        ring.unread_alert = false;
        ring.events.clear();
        ring.unpresented.clear();
        // No subscriber is not an error.
        self.broadcast(&mut ring, StreamFrame::InvalidSession);
    }

    fn enter(ring: &mut Ring, epoch: Epoch) {
        ring.epoch = epoch;
        ring.next = 1;
        ring.events.clear();
        ring.unpresented.clear();
    }

    /// Journal `event` and send it to the live subscribers.
    pub fn publish(&self, event: SubscriptionEvent) -> Cursor {
        let mut ring = self.ring.write();
        let sequenced = self.append_live(&mut ring, event);
        let cursor = sequenced.cursor;
        self.broadcast(&mut ring, StreamFrame::Event(Box::new(sequenced)));
        cursor
    }

    fn broadcast(&self, ring: &mut Ring, frame: StreamFrame) {
        let observed = Observation::ordinary(frame);
        ring.presenters
            .retain(|tx| tx.try_send((observed.frame.clone(), None)).is_ok());
        let _ = self.internal.send(observed.clone());
        let _ = self.live.send(observed.clone());
        let _ = self.direct.send(observed);
    }

    /// Publish a live event and count the eligible frontends it reached.
    /// Replay serves it only after a successful handoff.
    pub async fn publish_to_live(&self, event: SubscriptionEvent) -> usize {
        let delivery = LivePresentation::default();
        let (presented, observe) = watch::channel(None);
        let cursor = {
            let mut ring = self.ring.write();
            let sequenced = self.append_live(&mut ring, event);
            let cursor = sequenced.cursor;
            ring.unpresented.insert(cursor.seq);
            let frame = StreamFrame::Event(Box::new(sequenced));
            delivery.start(
                self.direct
                    .send(Observation::ordinary(frame.clone()))
                    .unwrap_or_default(),
            );
            let observed = Observation {
                frame: frame.clone(),
                presented: Some(observe),
            };
            let _ = self.internal.send(observed.clone());
            let _ = self.live.send(observed);
            let (mut handed, mut full) = (0_usize, 0_usize);
            ring.presenters.retain(|tx| {
                match tx.try_send((frame.clone(), Some(delivery.receipt()))) {
                    Ok(()) => {
                        handed += 1;
                        true
                    }
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        full += 1;
                        true
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => false,
                }
            });
            tracing::debug!(
                operation = "live presentation",
                handed,
                full,
                "presenters offered"
            );
            cursor
        };
        let count = delivery.count().await;
        let mut ring = self.ring.write();
        let current = count > 0 && cursor.epoch == ring.epoch;
        tracing::debug!(
            operation = "live presentation",
            presented = count,
            outcome = if current {
                "presented"
            } else if count > 0 {
                "epoch changed"
            } else {
                "not presented"
            }
        );
        if current {
            ring.unpresented.remove(&cursor.seq);
        }
        let _ = presented.send(Some(current));
        if current {
            count
        } else {
            0
        }
    }

    /// Journal `event` as one of the session's standing events: sent live
    /// like [`Self::publish`], and kept until the session ends so a
    /// subscriber that connects later is handed it ([`Self::connect`],
    /// [`Self::standing`]).
    pub fn publish_standing(&self, event: SubscriptionEvent) -> Cursor {
        let mut ring = self.ring.write();
        let sequenced = self.append_live(&mut ring, event);
        let cursor = sequenced.cursor;
        ring.standing.push(Standing {
            key: None,
            sequenced: sequenced.clone(),
        });
        self.broadcast(&mut ring, StreamFrame::Event(Box::new(sequenced)));
        cursor
    }

    /// Journal `event` as the current value of the session state `key` (a
    /// voice roster, the call we are in): sent live like [`Self::publish`],
    /// and kept as a standing event in place of the value `key` held before,
    /// so a subscriber that connects later is handed the state as it is now
    /// and then the live changes.
    pub fn publish_state(&self, key: &str, event: SubscriptionEvent) -> Cursor {
        let mut ring = self.ring.write();
        ring.standing.retain(|s| s.key.as_deref() != Some(key));
        let sequenced = self.append_live(&mut ring, event);
        let cursor = sequenced.cursor;
        ring.standing.push(Standing {
            key: Some(key.to_owned()),
            sequenced: sequenced.clone(),
        });
        self.broadcast(&mut ring, StreamFrame::Event(Box::new(sequenced)));
        cursor
    }

    /// Track newly published alerts under the same lock as acknowledgement.
    /// Resync resequences standing events without publishing them again.
    fn append_live(&self, ring: &mut Ring, event: SubscriptionEvent) -> Sequenced {
        if matches!(
            event,
            SubscriptionEvent::Notification(NotificationEvent::SystemAlert { .. })
        ) {
            ring.unread_alert = true;
        }
        ring.append(event, self.capacity)
    }

    /// Whether this session has an alert published since the inbox was opened.
    #[must_use]
    pub fn has_unread_alert(&self) -> bool {
        self.ring.read().unread_alert
    }

    /// Acknowledge alerts already published in this session.
    pub fn acknowledge_alerts(&self) {
        self.ring.write().unread_alert = false;
    }

    /// The state `key` ended (the call was left): later subscribers are not
    /// handed its last value.
    pub fn clear_state(&self, key: &str) {
        let mut ring = self.ring.write();
        ring.standing.retain(|s| s.key.as_deref() != Some(key));
    }

    /// This session's standing events with their cursors, oldest first: the
    /// snapshot a window that just opened is handed before its live events.
    #[must_use]
    pub fn standing(&self) -> Vec<Sequenced> {
        self.ring
            .read()
            .standing
            .iter()
            .map(|s| s.sequenced.clone())
            .collect()
    }

    /// The current position: the cursor of the last event published in this
    /// epoch (seq 0 before the first).
    #[must_use]
    pub fn head(&self) -> Cursor {
        let ring = self.ring.read();
        Cursor {
            epoch: ring.epoch,
            seq: ring.next - 1,
        }
    }

    /// Subscribe from `from`: `None` for live events only; otherwise
    /// [`Self::replay`]'s frames first, then live.
    #[must_use]
    pub fn subscribe(&self, from: Option<Cursor>) -> EventStream {
        let ring = self.ring.read();
        let live = self.live.subscribe();
        let first = from.map_or_default(|from| replay_from(&ring, from));
        EventStream {
            source: Source::Journal {
                first: first.into(),
                live: Some(live),
                observing: None,
            },
        }
    }

    /// Subscribe a Host worker that observes events without presenting them.
    #[must_use]
    pub fn subscribe_internal(&self) -> EventStream {
        let _ring = self.ring.read();
        EventStream {
            source: Source::Journal {
                first: VecDeque::new(),
                live: Some(self.internal.subscribe()),
                observing: None,
            },
        }
    }

    /// A frontend connection's stream, the session's standing events first:
    /// with no cursor (a frontend that just connected, or reloaded after
    /// `InvalidSession`) all of them, then live; from a cursor this epoch
    /// still serves (a frontend process started again with the cursor it
    /// kept, which holds nothing it was shown) the standing events at or
    /// before it, then [`Self::replay`]'s frames, then live. Every frame
    /// comes in cursor order. Taken under the journal's lock, so the snapshot
    /// and the live stream neither overlap nor leave a gap.
    #[must_use]
    pub fn connect(&self, from: Option<Cursor>) -> EventStream {
        let ring = self.ring.read();
        let live = self.live.subscribe();
        let first = connect_frames(&ring, from);
        EventStream {
            source: Source::Journal {
                first,
                live: Some(live),
                observing: None,
            },
        }
    }

    /// Connect a frontend whose stream has a separate filter or final channel.
    #[must_use]
    pub fn connect_presenting(&self, from: Option<Cursor>) -> PresentingStream {
        self.presenter(|ring| connect_frames(ring, from))
    }

    /// A desktop process receives frames live and resumes per window.
    #[must_use]
    pub fn subscribe_presenting(&self) -> PresentingStream {
        self.presenter(|_| VecDeque::new())
    }

    fn presenter(&self, first: impl FnOnce(&Ring) -> VecDeque<StreamFrame>) -> PresentingStream {
        let mut ring = self.ring.write();
        let (tx, rx) = mpsc::channel(self.live_capacity);
        ring.presenters.retain(|presenter| !presenter.is_closed());
        ring.presenters.push(tx);
        PresentingStream {
            first: first(&ring),
            live: Some(rx),
        }
    }

    /// Connect an in-process frontend that accepts every event directly.
    #[must_use]
    pub fn subscribe_frontend(&self) -> EventStream {
        let _ring = self.ring.read();
        EventStream {
            source: Source::Journal {
                first: VecDeque::new(),
                live: Some(self.direct.subscribe()),
                observing: None,
            },
        }
    }

    /// What followed `from` and `Resumed` when `from` is this epoch's and the
    /// ring still covers it; otherwise `InvalidSession`. For a consumer that
    /// takes live frames elsewhere (the GUI's windows share one live stream)
    /// and so dedupes by cursor.
    #[must_use]
    pub fn replay(&self, from: Cursor) -> Vec<StreamFrame> {
        replay_from(&self.ring.read(), from)
    }
}

fn connect_frames(ring: &Ring, from: Option<Cursor>) -> VecDeque<StreamFrame> {
    let replay = from.map(|from| replay_from(ring, from));
    let served = replay
        .as_ref()
        .is_none_or(|frames| !matches!(frames.as_slice(), [StreamFrame::InvalidSession]));
    let mut first: VecDeque<StreamFrame> = ring
        .standing
        .iter()
        .filter(|s| served && from.is_none_or(|from| s.sequenced.cursor.seq <= from.seq))
        .map(|s| StreamFrame::Event(Box::new(s.sequenced.clone())))
        .collect();
    first.extend(replay.unwrap_or_default());
    first
}

fn replay_from(ring: &Ring, from: Cursor) -> Vec<StreamFrame> {
    let head = ring.next - 1;
    let oldest = ring.events.front().map_or(ring.next, |e| e.cursor.seq);
    // Served when the cursor is this epoch's, not ahead of the head, and
    // nothing after it was evicted.
    if from.epoch == ring.epoch && from.seq <= head && from.seq + 1 >= oldest {
        let mut frames: Vec<StreamFrame> = ring
            .events
            .iter()
            .filter(|e| e.cursor.seq > from.seq && !ring.unpresented.contains(&e.cursor.seq))
            .cloned()
            .map(|s| StreamFrame::Event(Box::new(s)))
            .collect();
        frames.push(StreamFrame::Resumed(Cursor {
            epoch: ring.epoch,
            seq: head,
        }));
        frames
    } else {
        vec![StreamFrame::InvalidSession]
    }
}

/// One subscriber's stream: its replay, then the live frames — from this
/// process's journal, or from a channel another transport feeds (the
/// daemon client's bus stream, plan E1.1).
pub struct EventStream {
    source: Source,
}

enum Source {
    Journal {
        first: VecDeque<StreamFrame>,
        live: Option<broadcast::Receiver<Observation>>,
        observing: Option<Observation>,
    },
    Channel(tokio::sync::mpsc::Receiver<StreamFrame>),
}

impl EventStream {
    /// A stream fed by `frames`: the frames as the sender orders them (a
    /// bus client relays the host's, replay and `Resumed` included).
    #[must_use]
    pub fn from_channel(frames: tokio::sync::mpsc::Receiver<StreamFrame>) -> Self {
        Self {
            source: Source::Channel(frames),
        }
    }

    /// The next frame, or `None` once the stream has ended (the journal or
    /// the channel is gone, or the subscriber fell behind and was sent
    /// `InvalidSession`).
    pub async fn next(&mut self) -> Option<StreamFrame> {
        match &mut self.source {
            Source::Channel(frames) => frames.recv().await,
            Source::Journal {
                first,
                live,
                observing,
            } => {
                if let Some(frame) = first.pop_front() {
                    return Some(frame);
                }
                loop {
                    if observing.is_none() {
                        *observing = match live.as_mut()?.recv().await {
                            Ok(observation) => Some(observation),
                            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                                tracing::warn!(skipped, "event subscriber fell behind; it reloads");
                                *live = None;
                                return Some(StreamFrame::InvalidSession);
                            }
                            Err(broadcast::error::RecvError::Closed) => {
                                *live = None;
                                return None;
                            }
                        };
                    }
                    let accepted = match observing.as_mut()?.presented.as_mut() {
                        Some(presented) => presented
                            .wait_for(Option::is_some)
                            .await
                            .is_ok_and(|decision| *decision == Some(true)),
                        None => true,
                    };
                    let frame = observing.take()?.frame;
                    if accepted {
                        return Some(frame);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
