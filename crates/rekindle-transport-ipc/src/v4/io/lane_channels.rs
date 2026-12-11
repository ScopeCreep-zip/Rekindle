//! Priority-separated channels for wire bytes to the write task.
//!
//! Five channels: Control > Audit > Handoff > Data (lifecycle) > Bulk (payload).
//!
//! All five channels are crossbeam bounded: the write task is a thread
//! and waits on the five together (`select!`). A lane, which is a task, sends with
//! [`LaneChannels::send_when_room`]: a channel with no room is a state it
//! leaves by an event, the write task taking a frame ([`LaneReceivers::
//! made_room`]), never by the passing of time. The wait is bounded
//! (`config::Deadlines::send_stall`): a write task that takes nothing for
//! that long is writing to a peer that has stopped reading.
//!
//! A small frame travels as a [`Sealed`] packet, with the share of the
//! connection's send window the application was charged for it
//! (`wire::outbound::Charge`), which the write task gives back when the
//! packet is written.
//!
//! The bulk channel carries transfers' sealed chunks, each in the pooled
//! send buffer it was sealed in (`bulk::pool::WireBuf`), which returns to
//! its pool when the write task lets it go. Nothing else takes that
//! channel. Small-frame channels carry `Vec<u8>`.
//!
//! Shutdown sequence:
//! 1. Control loop exits → `LaneChannels` dropped → crossbeam senders dropped
//! 2. Write task's crossbeam `recv()` returns `Err(Disconnected)`
//! 3. Write task exits → socket closed → peer gets EOF

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::v4::bulk::pool::WireBuf;
use crate::v4::config::PerLane;
use crate::v4::wire::lane::Lane;
use crate::v4::wire::outbound::Charge;

// ---------------------------------------------------------------------------
// SendError
// ---------------------------------------------------------------------------

/// A small frame's sealed packet on its way to the write task.
pub struct Sealed {
    packet: Vec<u8>,
    charge: Option<Charge>,
    /// The packet is the session's GOODBYE ([`Self::closing`]).
    closes: bool,
}

impl Sealed {
    /// The packet of a frame the application queued, with the share of
    /// the send window it was charged.
    #[must_use]
    pub(crate) fn charged(packet: Vec<u8>, charge: Charge) -> Self {
        Self { packet, charge: Some(charge), closes: false }
    }

    /// The packet of a frame a lane originated: it was charged nothing.
    #[must_use]
    pub fn of_lane(packet: Vec<u8>) -> Self {
        Self { packet, charge: None, closes: false }
    }

    /// This packet as the session's GOODBYE: what every channel holds when
    /// the write task takes it is written before it
    /// ([`LaneReceivers::next`]).
    #[must_use]
    pub(crate) fn closing(self) -> Self {
        Self { closes: true, ..self }
    }

    /// The packet, and the charge to hold until it is written.
    pub(crate) fn into_parts(self) -> (Vec<u8>, Option<Charge>) {
        (self.packet, self.charge)
    }

    /// The packet's bytes on the wire.
    fn len(&self) -> usize {
        self.packet.len()
    }
}

/// Errors from lane channel send operations.
#[derive(Debug)]
pub enum SendError {
    /// The write task took nothing from the lane's channel within the
    /// send stall deadline.
    Stalled,
    /// The write task has exited — all receivers dropped.
    ChannelClosed,
}

/// What a lane waiting for room in its channel waits on.
#[derive(Default)]
struct Room {
    /// Lanes waiting, or about to.
    waiting: AtomicUsize,
    made: tokio::sync::Notify,
}

/// One lane's wait, counted while it lasts.
struct Waiting<'room>(&'room Room);

impl<'room> Waiting<'room> {
    fn on(room: &'room Room) -> Self {
        room.waiting.fetch_add(1, Ordering::SeqCst);
        Self(room)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.waiting.fetch_sub(1, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------
// LaneChannels / BulkWireSender / LaneReceivers
// ---------------------------------------------------------------------------

/// Small-frame sender — cloneable for distribution to lane tasks.
///
/// Each lane task, audit merge task, and drain pipeline needs to send
/// outbound wire bytes to the write task. crossbeam::channel::Sender is
/// Clone (Arc-based internally), so cloning LaneChannels is 4 atomic
/// increments — no allocation, no contention.
#[derive(Clone)]
pub struct LaneChannels {
    control_tx: crossbeam::channel::Sender<Sealed>,
    audit_tx: crossbeam::channel::Sender<Sealed>,
    handoff_tx: crossbeam::channel::Sender<Sealed>,
    data_tx: crossbeam::channel::Sender<Sealed>,
    room: Arc<Room>,
    stall: Duration,
}

/// The bulk channel's sending end: the workers that seal chunks send each
/// in its buffer and never wait (`bulk::send`). The channel holds every
/// send buffer the process has, so a worker never finds it full.
pub type BulkWireSender = crossbeam::channel::Sender<WireBuf>;

/// The most bytes of small frames a write task takes to write together.
/// Frames beyond it stay in their channels for the next write, so one
/// write's buffer is bounded whatever the lanes have queued.
const MAX_COALESCE_BYTES: usize = 256 * 1024;

/// What a write task writes next ([`LaneReceivers::next`]).
pub(crate) enum Next {
    /// Small frames, each already given to the task, to write together.
    Small,
    /// One transfer's chunk, written from its own buffer.
    Bulk(WireBuf),
    /// The Control lane has ended: nothing more is to be written.
    Closed,
}

/// Receiver side — owned by the write task. What is written next, and in
/// what order, is decided here, once, for both write tasks
/// ([`Self::next`]); a write task is only how the bytes reach the socket.
///
/// A lane other than Control may end before the session does. Its channel
/// is then one that never delivers (`crossbeam::channel::never`): the set
/// waited on stays these five, a fixed set the wait registers on its own
/// stack, and an ended lane is simply never ready. Taking what is next
/// allocates nothing.
pub struct LaneReceivers {
    control_rx: crossbeam::channel::Receiver<Sealed>,
    audit_rx: crossbeam::channel::Receiver<Sealed>,
    handoff_rx: crossbeam::channel::Receiver<Sealed>,
    data_rx: crossbeam::channel::Receiver<Sealed>,
    bulk_rx: crossbeam::channel::Receiver<WireBuf>,
    room: Arc<Room>,
    /// A GOODBYE taken and not yet given, with what the other channels
    /// held when it was taken.
    closing: Option<Closing>,
}

/// A GOODBYE held until what was queued before it is written: the frames
/// the Audit, Handoff and Data channels held, in that order, and the
/// chunks the bulk channel held, when the write task took it. As TCP's FIN
/// follows the data queued before it (`net/ipv4/tcp_output.c`
/// `tcp_send_fin`): the peer refuses traffic once it has read a GOODBYE
/// (`session::state::SessionState::allows`), so a frame queued before it
/// and written after would be lost.
struct Closing {
    goodbye: Sealed,
    small: [usize; 3],
    chunks: usize,
}

impl LaneReceivers {
    /// The write task has taken frames from the small-frame channels:
    /// whichever lanes wait for room look again. Called after the frames
    /// are taken. With no lane waiting it costs one atomic load.
    fn made_room(&self) {
        if self.room.waiting.load(Ordering::SeqCst) > 0 {
            self.room.made.notify_waiters();
        }
    }

    /// Take what is to be written next, waiting while nothing is.
    ///
    /// Small frames come first: every one waiting, up to
    /// [`MAX_COALESCE_BYTES`], is given to `take` in the order it is to be
    /// written. A frame taken from a channel is given before any taken
    /// after it from the same channel; between channels Control's are
    /// given first, then Audit's, Handoff's and Data's. A chunk is taken
    /// only when no small frame waits. After a wait, the frame that ended
    /// it is given first: it left its channel before anything taken after.
    ///
    /// A GOODBYE ([`Sealed::closing`]) is the exception to Control's
    /// precedence: it is given once every frame and chunk the other
    /// channels held when it was taken has been, and before anything
    /// queued after it ([`Closing`]).
    pub(crate) fn next(&mut self, mut take: impl FnMut(Sealed)) -> Next {
        loop {
            if let Some(next) = self.next_before_goodbye(&mut take) {
                return next;
            }
            if self.take_small(None, &mut take) {
                return Next::Small;
            }
            // A GOODBYE held with nothing given: what precedes it is
            // decided by what it was held with.
            if self.closing.is_some() {
                continue;
            }
            if let Ok(chunk) = self.bulk_rx.try_recv() {
                return Next::Bulk(chunk);
            }
            match self.wait() {
                Woke::Small(frame) => {
                    if self.take_small(Some(frame), &mut take) {
                        return Next::Small;
                    }
                }
                Woke::Bulk(chunk) => return Next::Bulk(chunk),
                Woke::Closed => return Next::Closed,
                // A lane other than Control ended: look again without it.
                Woke::LaneEnded => {}
            }
        }
    }

    /// While a GOODBYE is held: the frames queued before it, else a chunk
    /// queued before it, else the GOODBYE with the Control frames after
    /// it. `None` when none is held.
    fn next_before_goodbye(&mut self, take: &mut impl FnMut(Sealed)) -> Option<Next> {
        let closing = self.closing.as_mut()?;
        let mut bytes = 0;
        let mut any = false;
        for (rx, before) in [&self.audit_rx, &self.handoff_rx, &self.data_rx].into_iter().zip(&mut closing.small) {
            while *before > 0 && bytes < MAX_COALESCE_BYTES {
                // A channel only this task takes from holds at least what
                // it held; one whose lane ended holds nothing more.
                let Ok(frame) = rx.try_recv() else {
                    *before = 0;
                    break;
                };
                *before -= 1;
                bytes += frame.len();
                any = true;
                take(frame);
            }
        }
        if any {
            self.made_room();
            return Some(Next::Small);
        }
        if closing.chunks > 0 {
            if let Ok(chunk) = self.bulk_rx.try_recv() {
                closing.chunks -= 1;
                return Some(Next::Bulk(chunk));
            }
            closing.chunks = 0;
        }
        let Closing { goodbye, .. } = self.closing.take()?;
        take(goodbye);
        self.take_small(None, take);
        Some(Next::Small)
    }

    /// Give `take` the frame `first`, then every small frame waiting, up
    /// to the coalescing bound; whether any was given. A GOODBYE met on
    /// the way is held, with what the other channels hold once this take
    /// ends ([`Closing`]): no Control frame after it is taken, and the
    /// other channels' frames, which were queued before it, still are.
    /// The lanes waiting for room are told it was made.
    fn take_small(&mut self, first: Option<Sealed>, take: &mut impl FnMut(Sealed)) -> bool {
        let mut bytes = 0;
        let mut any = false;
        let mut goodbye = None;
        // Whether the bound has room for another frame.
        let mut give = |frame: Sealed| {
            bytes += frame.len();
            any = true;
            take(frame);
            bytes < MAX_COALESCE_BYTES
        };
        let mut room_left = true;
        if let Some(frame) = first {
            if frame.closes {
                goodbye = Some(frame);
            } else {
                room_left = give(frame);
            }
        }
        while room_left && goodbye.is_none() {
            match self.control_rx.try_recv() {
                Ok(frame) if frame.closes => goodbye = Some(frame),
                Ok(frame) => room_left = give(frame),
                Err(_) => break,
            }
        }
        for rx in [&self.audit_rx, &self.handoff_rx, &self.data_rx] {
            while room_left {
                match rx.try_recv() {
                    Ok(frame) => room_left = give(frame),
                    Err(_) => break,
                }
            }
        }
        if let Some(goodbye) = goodbye {
            self.closing = Some(Closing {
                goodbye,
                small: [self.audit_rx.len(), self.handoff_rx.len(), self.data_rx.len()],
                chunks: self.bulk_rx.len(),
            });
        }
        if any {
            self.made_room();
        }
        any
    }

    /// Block until a channel has something or loses its last sender. A
    /// channel other than Control's that lost it never delivers from then
    /// on.
    fn wait(&mut self) -> Woke {
        /// A channel whose lane has ended.
        enum Ended {
            Audit,
            Handoff,
            Data,
            Bulk,
        }

        let ended = crossbeam::select! {
            recv(self.control_rx) -> frame => return frame.map_or(Woke::Closed, Woke::Small),
            recv(self.audit_rx) -> frame => match frame {
                Ok(frame) => return Woke::Small(frame),
                Err(_) => Ended::Audit,
            },
            recv(self.handoff_rx) -> frame => match frame {
                Ok(frame) => return Woke::Small(frame),
                Err(_) => Ended::Handoff,
            },
            recv(self.data_rx) -> frame => match frame {
                Ok(frame) => return Woke::Small(frame),
                Err(_) => Ended::Data,
            },
            recv(self.bulk_rx) -> chunk => match chunk {
                Ok(chunk) => return Woke::Bulk(chunk),
                Err(_) => Ended::Bulk,
            },
        };
        match ended {
            Ended::Audit => self.audit_rx = crossbeam::channel::never(),
            Ended::Handoff => self.handoff_rx = crossbeam::channel::never(),
            Ended::Data => self.data_rx = crossbeam::channel::never(),
            Ended::Bulk => self.bulk_rx = crossbeam::channel::never(),
        }
        Woke::LaneEnded
    }

    /// Let go of every chunk still queued, so its buffer returns to its
    /// pool now: a write task that has ended writes none of them, and the
    /// channel itself lives for as long as a worker holds its other end.
    pub(crate) fn discard_chunks(&self) {
        while self.bulk_rx.try_recv().is_ok() {}
    }
}

/// What ended a write task's wait.
enum Woke {
    Small(Sealed),
    Bulk(WireBuf),
    Closed,
    LaneEnded,
}

impl LaneChannels {
    /// The five channels: each lane's holding its depth in `sealed`
    /// packets (`config::Queues::sealed`), the bulk channel `bulk` chunks
    /// (as many as the process has send buffers: every chunk is in one).
    /// A lane waits at most `stall` for room in its own.
    pub fn new(sealed: PerLane, bulk: usize, stall: Duration) -> (Self, BulkWireSender, LaneReceivers) {
        let (control_tx, control_rx) = crossbeam::channel::bounded(sealed.control);
        let (audit_tx, audit_rx) = crossbeam::channel::bounded(sealed.audit);
        let (handoff_tx, handoff_rx) = crossbeam::channel::bounded(sealed.handoff);
        let (data_tx, data_rx) = crossbeam::channel::bounded(sealed.data);
        let (bulk_tx, bulk_rx) = crossbeam::channel::bounded(bulk);
        let room = Arc::new(Room::default());

        (
            Self { control_tx, audit_tx, handoff_tx, data_tx, room: Arc::clone(&room), stall },
            bulk_tx,
            LaneReceivers {
                control_rx,
                audit_rx,
                handoff_rx,
                data_rx,
                bulk_rx,
                room,
                closing: None,
            },
        )
    }

    /// Hand `packet` to the write task on `lane`'s channel, waiting for
    /// room in it.
    ///
    /// The wait follows the one protocol that misses no event: the lane
    /// is counted as waiting and registered for the write task's signal,
    /// tries again, and only then waits. Room made before it registered
    /// is found by that try; room made after raises the signal.
    ///
    /// # Errors
    ///
    /// `ChannelClosed` when the write task has ended; `Stalled` when it
    /// made no room for this packet within the send stall deadline.
    pub async fn send_when_room(&self, lane: Lane, packet: Sealed) -> Result<(), SendError> {
        use crossbeam::channel::TrySendError;

        let tx = match lane {
            Lane::Control => &self.control_tx,
            Lane::Audit => &self.audit_tx,
            Lane::Handoff => &self.handoff_tx,
            Lane::Data => &self.data_tx,
        };
        let mut packet = match tx.try_send(packet) {
            Ok(()) => return Ok(()),
            Err(TrySendError::Disconnected(_)) => return Err(SendError::ChannelClosed),
            Err(TrySendError::Full(returned)) => returned,
        };

        let room = &*self.room;
        let _waiting = Waiting::on(room);
        let sent = async move {
            loop {
                let made = room.made.notified();
                tokio::pin!(made);
                made.as_mut().enable();
                packet = match tx.try_send(packet) {
                    Ok(()) => return Ok(()),
                    Err(TrySendError::Disconnected(_)) => return Err(SendError::ChannelClosed),
                    Err(TrySendError::Full(returned)) => returned,
                };
                made.await;
            }
        };
        tokio::time::timeout(self.stall, sent).await.unwrap_or_else(|_| {
            tracing::warn!(?lane, stall = ?self.stall, "the write task made no room: the peer has stopped reading");
            Err(SendError::Stalled)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    use super::*;

    fn packet(byte: u8) -> Sealed {
        Sealed::of_lane(vec![byte])
    }

    /// Under a runtime whose clock does not run: the wait's deadline is
    /// armed on it, and never reached here.
    #[tokio::test(start_paused = true)]
    async fn a_lane_with_no_room_waits_for_the_write_task_and_no_longer() {
        let (lanes, _bulk, receivers) = LaneChannels::new(PerLane::all(1), 1, Duration::from_secs(3600));
        let mut context = Context::from_waker(Waker::noop());

        let mut first = std::pin::pin!(lanes.send_when_room(Lane::Control, packet(1)));
        assert!(matches!(first.as_mut().poll(&mut context), Poll::Ready(Ok(()))), "room: sent at once");

        let mut second = std::pin::pin!(lanes.send_when_room(Lane::Control, packet(2)));
        assert!(second.as_mut().poll(&mut context).is_pending(), "no room: it waits");
        receivers.made_room();
        assert!(second.as_mut().poll(&mut context).is_pending(), "a signal with no room made is checked, not trusted");

        assert_eq!(receivers.control_rx.try_recv().map(|sealed| sealed.into_parts().0).ok(), Some(vec![1]));
        receivers.made_room();
        assert!(matches!(second.as_mut().poll(&mut context), Poll::Ready(Ok(()))), "room made: sent");
        assert_eq!(receivers.control_rx.try_recv().map(|sealed| sealed.into_parts().0).ok(), Some(vec![2]));
    }

    #[test]
    fn room_made_before_a_lane_registers_is_found() {
        let (lanes, _bulk, receivers) = LaneChannels::new(PerLane::all(1), 1, Duration::from_secs(3600));
        let mut context = Context::from_waker(Waker::noop());
        let mut first = std::pin::pin!(lanes.send_when_room(Lane::Audit, packet(1)));
        assert!(first.as_mut().poll(&mut context).is_ready());

        // The write task takes the frame and signals before the next
        // sender has been polled at all: nobody was waiting to hear it.
        let mut second = std::pin::pin!(lanes.send_when_room(Lane::Audit, packet(2)));
        assert!(receivers.audit_rx.try_recv().is_ok());
        receivers.made_room();
        assert!(matches!(second.as_mut().poll(&mut context), Poll::Ready(Ok(()))));
    }

    #[test]
    fn a_lane_is_told_when_the_write_task_has_ended() {
        let (lanes, _bulk, receivers) = LaneChannels::new(PerLane::all(1), 1, Duration::from_secs(3600));
        let mut context = Context::from_waker(Waker::noop());
        drop(receivers);
        let mut sent = std::pin::pin!(lanes.send_when_room(Lane::Data, packet(1)));
        assert!(matches!(sent.as_mut().poll(&mut context), Poll::Ready(Err(SendError::ChannelClosed))));
    }

    /// The frames a write task is given by one `next`, by their first byte.
    fn taken(receivers: &mut LaneReceivers) -> (Vec<u8>, Next) {
        let mut frames = Vec::new();
        let next = receivers.next(|frame| frames.push(frame.into_parts().0[0]));
        (frames, next)
    }

    #[test]
    fn small_frames_are_written_control_first_and_a_chunk_only_when_none_waits() {
        let (lanes, bulk, mut receivers) = LaneChannels::new(PerLane::all(4), 1, Duration::from_secs(3600));
        let pool = crate::v4::bulk::pool::test_pool(1, crate::v4::bulk::Policy::default());
        let chunk = pool.try_acquire(1, crate::v4::bulk::Class::default()).expect("the pool's one buffer");
        assert!(bulk.try_send(chunk).is_ok(), "the bulk channel has room");
        for (tx, byte) in [(&lanes.data_tx, 1), (&lanes.handoff_tx, 2), (&lanes.audit_tx, 3), (&lanes.control_tx, 4), (&lanes.control_tx, 5)] {
            assert!(tx.try_send(packet(byte)).is_ok(), "room");
        }

        let (frames, next) = taken(&mut receivers);
        assert!(matches!(next, Next::Small));
        assert_eq!(frames, [4, 5, 3, 2, 1], "Control's in their order, then Audit's, Handoff's, Data's");
        assert!(matches!(taken(&mut receivers), (frames, Next::Bulk(_)) if frames.is_empty()), "no small frame waits: the chunk");

        // A lane other than Control ending ends nothing; Control's does.
        let LaneChannels { control_tx, audit_tx, handoff_tx, data_tx, .. } = lanes;
        drop((audit_tx, handoff_tx, data_tx, bulk));
        assert!(control_tx.try_send(packet(6)).is_ok(), "room");
        assert!(matches!(taken(&mut receivers), (frames, Next::Small) if frames == [6]));
        drop(control_tx);
        assert!(matches!(taken(&mut receivers), (frames, Next::Closed) if frames.is_empty()));
    }

    /// A GOODBYE is written after everything every channel held when the
    /// write task took it, a transfer's chunk included, and before
    /// anything queued after: the peer refuses traffic once it has read a
    /// GOODBYE, so a frame queued before it and written after would be
    /// lost.
    #[test]
    fn a_goodbye_is_written_after_everything_queued_before_it() {
        let (lanes, bulk, mut receivers) = LaneChannels::new(PerLane::all(4), 2, Duration::from_secs(3600));
        let pool = crate::v4::bulk::pool::test_pool(2, crate::v4::bulk::Policy::default());
        let chunk = || pool.try_acquire(1, crate::v4::bulk::Class::default()).expect("a pooled buffer");
        assert!(bulk.try_send(chunk()).is_ok(), "the bulk channel has room");
        for (tx, byte) in [(&lanes.data_tx, 1), (&lanes.handoff_tx, 2), (&lanes.audit_tx, 3), (&lanes.control_tx, 4)] {
            assert!(tx.try_send(packet(byte)).is_ok(), "room");
        }
        assert!(lanes.control_tx.try_send(packet(5).closing()).is_ok(), "room");
        assert!(lanes.control_tx.try_send(packet(6)).is_ok(), "room");

        let (frames, next) = taken(&mut receivers);
        assert!(matches!(next, Next::Small));
        assert_eq!(frames, [4, 3, 2, 1], "Control's before the GOODBYE, then every other lane's");
        // Queued once the GOODBYE is taken: written after it.
        assert!(lanes.data_tx.try_send(packet(7)).is_ok(), "room");
        assert!(bulk.try_send(chunk()).is_ok(), "the bulk channel has room");
        assert!(matches!(taken(&mut receivers), (frames, Next::Bulk(_)) if frames.is_empty()), "the chunk queued before it");
        assert!(matches!(taken(&mut receivers), (frames, Next::Small) if frames == [5, 6, 7]), "the GOODBYE, then what followed it");
    }

    #[test]
    fn one_write_takes_no_more_small_frames_than_its_bound() {
        let (lanes, _bulk, mut receivers) = LaneChannels::new(PerLane::all(4), 1, Duration::from_secs(3600));
        // Each frame alone reaches the bound: the next stays for the next write.
        for byte in [1, 2] {
            assert!(lanes.control_tx.try_send(Sealed::of_lane(vec![byte; MAX_COALESCE_BYTES])).is_ok(), "room");
        }
        assert!(matches!(taken(&mut receivers), (frames, Next::Small) if frames == [1]));
        assert!(matches!(taken(&mut receivers), (frames, Next::Small) if frames == [2]));
    }

    /// What a write task does for every write, it does without the
    /// allocator: frames are handed on as they are, and a wait registers
    /// on the task's own stack.
    #[test]
    fn taking_what_is_written_next_allocates_nothing() {
        use crate::v4::io::allocations;

        let (lanes, bulk, mut receivers) = LaneChannels::new(PerLane::all(4), 1, Duration::from_secs(3600));
        for (tx, byte) in [(&lanes.control_tx, 1), (&lanes.audit_tx, 2), (&lanes.data_tx, 3)] {
            assert!(tx.try_send(packet(byte)).is_ok(), "room");
        }
        let mut taken = Vec::with_capacity(4);
        let (allocated, next) = allocations::during(|| receivers.next(|frame| taken.push(frame)));
        assert!(matches!(next, Next::Small) && taken.len() == 3);
        assert_eq!(allocated, 0, "small frames are taken as they are");

        // Every lane ends with nothing queued: each ending is found by a
        // wait, and the last of them, Control's, ends the task.
        drop((lanes, bulk));
        let (allocated, next) = allocations::during(|| receivers.next(|_| unreachable!("nothing is queued")));
        assert!(matches!(next, Next::Closed));
        assert_eq!(allocated, 0, "a wait registers its channels on the stack");
    }

    #[tokio::test(start_paused = true)]
    async fn a_write_task_that_makes_no_room_within_the_deadline_is_stalled() {
        let stall = Duration::from_secs(5);
        let (lanes, _bulk, _receivers) = LaneChannels::new(PerLane::all(1), 1, stall);
        lanes.send_when_room(Lane::Handoff, packet(1)).await.expect("room");

        let started = tokio::time::Instant::now();
        let stalled = lanes.send_when_room(Lane::Handoff, packet(2)).await;
        assert!(matches!(stalled, Err(SendError::Stalled)), "{stalled:?}");
        assert_eq!(started.elapsed(), stall, "at the deadline, to the instant");
    }
}
