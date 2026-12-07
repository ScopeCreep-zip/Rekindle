//! Transfer credit: how many chunks a sender may send before the receiver's
//! application has let go of what it was given.
//!
//! The unit is the chunk: what a receiver holds of a transfer is one
//! receive buffer and one reassembly slot for each, whatever its length.
//!
//! A limit is a count of chunks sent, absolute, and only rises: of all the
//! session's chunks (CHANNEL_CREDIT), and of one transfer's since its OPEN
//! or RESUME (STREAM_CREDIT). A grant states the limit, so one repeated or
//! overtaken changes nothing.
//!
//! The sender's end is a [`SendWindow`] for the session and one for each
//! transfer it dispatches. The receiver's is a [`ReceiveWindow`] for each,
//! fed by what has been released: every chunk a transfer takes carries a
//! [`Held`], whose drop is the release, wherever the chunk is dropped (by
//! the application, by a transfer that ends holding it, by a refusal). The
//! limit a receiver grants is what was released plus its window, so what it
//! holds unreleased is never more than the window.

use std::ops::Deref;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use tokio::sync::{Notify, Semaphore};

use crate::v4::bulk::pool::PlaintextBuf;

// ── The sender's end ────────────────────────────────────────────

/// The highest limit a window keeps: more chunks than any session sends.
const MOST: u64 = Semaphore::MAX_PERMITS as u64;

/// How many chunks a sender may send: the limit its peer last granted,
/// less what it has taken of it.
///
/// Those waiting for credit are served in the order they began to wait,
/// one chunk each: the transfers of a session waiting on its window share
/// what it is granted evenly, and a grant wakes only as many as it serves.
pub struct SendWindow {
    /// One permit for each chunk of the limit not yet taken.
    credit: Semaphore,
    limit: parking_lot::Mutex<u64>,
}

impl SendWindow {
    /// A window whose sender may send `limit` chunks before any grant.
    #[must_use]
    pub fn new(limit: u64) -> Self {
        let limit = limit.min(MOST);
        Self { credit: Semaphore::new(usize::try_from(limit).unwrap_or(Semaphore::MAX_PERMITS)), limit: parking_lot::Mutex::new(limit) }
    }

    /// The peer granted `limit`. A limit not above the present one is an
    /// earlier grant, and changes nothing.
    pub fn raise(&self, limit: u64) {
        let limit = limit.min(MOST);
        let mut granted = self.limit.lock();
        if let Some(more) = limit.checked_sub(*granted).filter(|more| *more > 0) {
            *granted = limit;
            self.credit.add_permits(usize::try_from(more).unwrap_or(Semaphore::MAX_PERMITS));
        }
    }

    /// The limit last granted.
    #[must_use]
    pub fn limit(&self) -> u64 {
        *self.limit.lock()
    }

    /// Credit for one chunk, waiting its turn for the peer's grant while
    /// the window is spent. Cancel-safe: a wait dropped has taken nothing,
    /// and gives up its turn.
    pub async fn take(&self) -> Credit<'_> {
        Credit(self.credit.acquire().await.expect("a send window's credit is never closed"))
    }
}

/// Credit taken for one chunk not yet sent. Dropped, it is given back: the
/// chunk was not sent, and the receiver will release nothing for it.
#[must_use]
pub struct Credit<'window>(tokio::sync::SemaphorePermit<'window>);

impl Credit<'_> {
    /// The chunk is to be sent: the credit is spent.
    pub fn spend(self) {
        self.0.forget();
    }
}

// ── The receiver's end ──────────────────────────────────────────

/// The windows a session's receiver grants under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Windows {
    /// The most chunks of the session, of every transfer together, held
    /// unreleased.
    pub session_chunks: u64,
    /// The most chunks of one transfer held unreleased.
    pub stream_chunks: u32,
}

impl Windows {
    /// The windows of a session of a process with `recv_buffers` receive
    /// buffers, whose transfers reorder within `reorder_window` chunks.
    ///
    /// A session holds at most half the buffers, so that one whose
    /// application reads nothing leaves the others some to receive into;
    /// a transfer at most half of that, so that one unread transfer leaves
    /// the session's others credit; and never more than the reassembly
    /// takes. Each is at least what a sender has before any grant.
    #[must_use]
    pub fn of(recv_buffers: usize, reorder_window: usize) -> Self {
        let session = recv_buffers / 2;
        Self {
            session_chunks: u64::try_from(session).unwrap_or(u64::MAX),
            stream_chunks: u32::try_from(session / 2).unwrap_or(u32::MAX),
        }
        .fitted(reorder_window)
    }

    /// These windows as a session can grant under them, whoever chose
    /// them: each at least what a sender has before any grant, a
    /// transfer's no more than the session's, nor than the `reorder_window`
    /// chunks its reassembly takes (a chunk further ahead is refused
    /// whatever its credit).
    #[must_use]
    pub fn fitted(self, reorder_window: usize) -> Self {
        use crate::v4::wire::constants::{INITIAL_SESSION_CREDIT_CHUNKS, INITIAL_STREAM_CREDIT_CHUNKS};
        let session_chunks = self.session_chunks.max(INITIAL_SESSION_CREDIT_CHUNKS);
        let most = u32::try_from(session_chunks.min(u64::try_from(reorder_window).unwrap_or(u64::MAX))).unwrap_or(u32::MAX);
        Self { session_chunks, stream_chunks: self.stream_chunks.min(most).max(INITIAL_STREAM_CREDIT_CHUNKS) }
    }
}

/// What a receiver has granted its sender of one window, and when a
/// further grant is due.
#[derive(Debug)]
pub struct ReceiveWindow {
    window: u64,
    granted: u64,
}

impl ReceiveWindow {
    /// A window of `window` chunks (at least one) whose sender has
    /// `granted` before any grant from it.
    #[must_use]
    pub fn new(window: u64, granted: u64) -> Self {
        Self { window: window.max(1), granted }
    }

    /// The limit the sender has been granted: a chunk beyond it was sent
    /// without credit.
    #[must_use]
    pub fn granted(&self) -> u64 {
        self.granted
    }

    /// The limit to grant now that `released` chunks have been let go of
    /// and `received` have arrived. `None` while nothing is owed, or while
    /// what is owed can wait.
    ///
    /// A grant is batched: it is made once it is worth half the window, so
    /// a receiver releasing one chunk at a time grants every half window,
    /// not every chunk. A sender that has spent its whole limit is granted
    /// whatever is owed at once: the stream is reliable and ordered, so
    /// `received` reaching the limit says the sender is waiting, and it
    /// need not say so itself. No released chunk's credit is left unusable
    /// by the batching.
    pub fn due(&mut self, released: u64, received: u64) -> Option<u64> {
        let limit = released.saturating_add(self.window);
        let owed = limit.saturating_sub(self.granted);
        let spent = received >= self.granted;
        (owed >= (self.window / 2).max(1) || (owed > 0 && spent)).then(|| {
            self.granted = limit;
            limit
        })
    }
}

/// What a session's receiver has released, counted by whoever drops a
/// [`Held`] or an [`EndHeld`], read by its Data lane.
#[derive(Default)]
pub struct Released {
    /// Chunks of the session released.
    chunks: AtomicU64,
    /// Transfer ends queued for the application and not yet taken.
    ends: AtomicUsize,
    changed: Notify,
}

impl Released {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// The session's chunks released so far.
    #[must_use]
    pub fn chunks(&self) -> u64 {
        self.chunks.load(Ordering::Acquire)
    }

    /// The transfer ends the application has yet to take.
    #[must_use]
    pub fn ends_untaken(&self) -> usize {
        self.ends.load(Ordering::Acquire)
    }

    /// Completes when a chunk has been released since this was last
    /// awaited to completion: one wake for any number of releases.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    /// A chunk of the session that no transfer holds was dropped: it is
    /// released to the session.
    pub fn chunk_dropped(&self) {
        self.chunks.fetch_add(1, Ordering::AcqRel);
        // Counted first, told after.
        self.changed.notify_one();
    }

    /// A transfer's end, queued for the application until what this
    /// returns drops.
    #[must_use]
    pub fn end(self: &Arc<Self>) -> EndHeld {
        self.ends.fetch_add(1, Ordering::AcqRel);
        EndHeld(Arc::clone(self))
    }
}

/// A received chunk's standing against the windows it was sent under. Its
/// drop releases the chunk: to its transfer's window, and to the session's
/// unless the session's was released when the chunk was set aside
/// (`stream::inbound`, early chunks).
pub struct Held {
    released: Arc<Released>,
    transfer: Arc<AtomicU64>,
    of_session: bool,
}

impl Held {
    /// A chunk taken by the transfer that counts its releases in
    /// `transfer`.
    #[must_use]
    pub fn new(released: &Arc<Released>, transfer: &Arc<AtomicU64>) -> Self {
        Self { released: Arc::clone(released), transfer: Arc::clone(transfer), of_session: true }
    }

    /// As [`Self::new`], for a chunk already released to the session.
    #[must_use]
    pub fn of_transfer_only(released: &Arc<Released>, transfer: &Arc<AtomicU64>) -> Self {
        Self { released: Arc::clone(released), transfer: Arc::clone(transfer), of_session: false }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.transfer.fetch_add(1, Ordering::AcqRel);
        if self.of_session {
            self.released.chunk_dropped();
        } else {
            self.released.changed.notify_one();
        }
    }
}

/// A transfer's end on its way to the application; taken when this drops.
pub struct EndHeld(Arc<Released>);

impl Drop for EndHeld {
    fn drop(&mut self) {
        self.0.ends.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A delivered chunk: its plaintext, held against its sender's credit for
/// as long as this lives. The buffer returns to its pool, then the chunk
/// is released.
pub struct HeldBuf {
    // Declared first: dropped first.
    buf: PlaintextBuf,
    #[expect(dead_code, reason = "held for its Drop, which releases the chunk")]
    held: Held,
}

impl HeldBuf {
    #[must_use]
    pub fn new(buf: PlaintextBuf, held: Held) -> Self {
        Self { buf, held }
    }
}

impl Deref for HeldBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.buf
    }
}

impl AsRef<[u8]> for HeldBuf {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

static_assertions::assert_impl_all!(HeldBuf: Send);

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    use super::*;

    #[test]
    fn a_sender_waits_for_a_grant_and_takes_no_more_than_it() {
        let window = SendWindow::new(1);
        let mut context = Context::from_waker(Waker::noop());

        let mut first = std::pin::pin!(window.take());
        let Poll::Ready(credit) = first.as_mut().poll(&mut context) else { panic!("the first chunk has credit") };
        credit.spend();

        let mut second = std::pin::pin!(window.take());
        assert!(second.as_mut().poll(&mut context).is_pending(), "the window is spent");
        window.raise(1);
        assert!(second.as_mut().poll(&mut context).is_pending(), "a grant of the present limit grants nothing");
        window.raise(2);
        let Poll::Ready(credit) = second.as_mut().poll(&mut context) else { panic!("the grant is credit for one more") };
        credit.spend();

        let mut third = std::pin::pin!(window.take());
        assert!(third.as_mut().poll(&mut context).is_pending());
        window.raise(1);
        assert_eq!(window.limit(), 2, "a limit never falls");
    }

    #[test]
    fn those_waiting_for_credit_are_granted_it_in_the_order_they_came() {
        let window = SendWindow::new(0);
        let mut context = Context::from_waker(Waker::noop());
        let mut first = std::pin::pin!(window.take());
        let mut second = std::pin::pin!(window.take());
        assert!(first.as_mut().poll(&mut context).is_pending());
        assert!(second.as_mut().poll(&mut context).is_pending());

        window.raise(1);
        assert!(second.as_mut().poll(&mut context).is_pending(), "the one chunk granted is the first waiter's");
        assert!(first.as_mut().poll(&mut context).is_ready());
        // A grant beyond what any session sends is kept, not overflowed.
        window.raise(u64::MAX);
        assert!(second.as_mut().poll(&mut context).is_ready());
        assert_eq!(window.limit(), MOST);
    }

    #[test]
    fn credit_not_spent_is_given_back_to_whoever_waits() {
        let window = SendWindow::new(1);
        let mut context = Context::from_waker(Waker::noop());
        let mut first = std::pin::pin!(window.take());
        let Poll::Ready(credit) = first.as_mut().poll(&mut context) else { panic!("credit") };

        let mut second = std::pin::pin!(window.take());
        assert!(second.as_mut().poll(&mut context).is_pending());
        drop(credit);
        assert!(second.as_mut().poll(&mut context).is_ready(), "the chunk was not sent: its credit is another's");
    }

    #[test]
    fn a_receiver_grants_what_was_released_plus_its_window_every_half_window() {
        // The sender starts with one chunk; the window is eight.
        let mut window = ReceiveWindow::new(8, 1);
        assert_eq!(window.due(0, 0), Some(8), "the whole window is owed at the start");
        assert_eq!(window.granted(), 8);
        // The sender has credit left: what is released is batched.
        for released in 1..4 {
            assert_eq!(window.due(released, 5), None, "less than half a window owed");
        }
        assert_eq!(window.due(4, 5), Some(12));
        assert_eq!(window.due(4, 5), None, "granted once");
        assert_eq!(window.due(20, 20), Some(28));
    }

    #[test]
    fn a_sender_that_has_spent_its_limit_is_granted_whatever_is_owed_at_once() {
        let mut window = ReceiveWindow::new(8, 8);
        assert_eq!(window.due(1, 7), None, "one chunk released, and the sender has credit for one more");
        assert_eq!(window.due(1, 8), Some(9), "the sender is waiting: the one chunk released is granted");
        assert_eq!(window.due(1, 8), None, "nothing more is owed");
        assert_eq!(window.due(0, 8), None, "a sender waiting on a receiver that has released nothing waits");
    }

    #[test]
    fn a_window_of_one_grants_at_every_release() {
        let mut window = ReceiveWindow::new(1, 1);
        assert_eq!(window.due(0, 0), None, "the sender has its one chunk already");
        assert_eq!(window.due(1, 1), Some(2));
        assert_eq!(window.due(2, 2), Some(3));
        // A window stated as none is one: a sender with no credit ever
        // could send nothing.
        assert_eq!(ReceiveWindow::new(0, 0).due(0, 0), Some(1));
    }

    #[test]
    fn a_chunk_is_released_where_it_is_dropped_and_its_buffer_first() {
        let released = Released::new();
        let transfer = Arc::new(AtomicU64::new(0));
        let mut context = Context::from_waker(Waker::noop());
        {
            let mut changed = std::pin::pin!(released.changed());
            assert!(changed.as_mut().poll(&mut context).is_pending(), "nothing released yet");
        }

        let chunk = HeldBuf::new(PlaintextBuf::Owned(bytes::Bytes::from_static(b"chunk")), Held::new(&released, &transfer));
        assert_eq!(&*chunk, b"chunk");
        assert_eq!((released.chunks(), transfer.load(Ordering::Acquire)), (0, 0));
        drop(chunk);
        assert_eq!((released.chunks(), transfer.load(Ordering::Acquire)), (1, 1));
        let mut changed = std::pin::pin!(released.changed());
        assert!(changed.as_mut().poll(&mut context).is_ready(), "a release before the wait is not missed");

        // A chunk set aside before its transfer opened was released to the
        // session then.
        drop(Held::of_transfer_only(&released, &transfer));
        assert_eq!((released.chunks(), transfer.load(Ordering::Acquire)), (1, 2));
    }

    #[test]
    fn windows_divide_the_receive_buffers_and_are_never_below_the_initial_credit() {
        assert_eq!(Windows::of(8, 256), Windows { session_chunks: 4, stream_chunks: 2 });
        assert_eq!(Windows::of(2, 256), Windows { session_chunks: 1, stream_chunks: 1 });
        assert_eq!(Windows::of(1, 256), Windows { session_chunks: 1, stream_chunks: 1 });
        assert_eq!(Windows::of(4096, 256), Windows { session_chunks: 2048, stream_chunks: 256 }, "no more than the reassembly takes");
    }

    #[test]
    fn chosen_windows_are_fitted_to_what_a_session_can_grant() {
        let chosen = Windows { session_chunks: 32, stream_chunks: 16 };
        assert_eq!(chosen.fitted(256), chosen, "windows a session can grant are kept");
        assert_eq!(
            Windows { session_chunks: 8, stream_chunks: 64 }.fitted(256),
            Windows { session_chunks: 8, stream_chunks: 8 },
            "a transfer's window is no more than its session's"
        );
        assert_eq!(
            Windows { session_chunks: 1024, stream_chunks: 512 }.fitted(256),
            Windows { session_chunks: 1024, stream_chunks: 256 },
            "nor than its reassembly takes"
        );
        assert_eq!(Windows { session_chunks: 0, stream_chunks: 0 }.fitted(256), Windows { session_chunks: 1, stream_chunks: 1 });
    }

    #[test]
    fn an_end_is_untaken_until_it_is_dropped() {
        let released = Released::new();
        let (first, second) = (released.end(), released.end());
        assert_eq!(released.ends_untaken(), 2);
        drop(first);
        assert_eq!(released.ends_untaken(), 1);
        drop(second);
        assert_eq!(released.ends_untaken(), 0);
    }
}
