//! What a read task waits on when it cannot go on, and how it is told it
//! can.
//!
//! A read task stops reading for four reasons: no receive buffer is free,
//! the decrypt pipeline has no place, a lane's channel is full of frames
//! it holds for that lane, or a key rotation's answer is not in yet. Each
//! is a state it leaves by an event, never by the passing of time:
//! whoever frees the buffer, the place or the room, or gives the answer,
//! raises the task's wake.
//!
//! The protocol is the same for every such wait, so that no event is
//! missed:
//!
//! 1. the task says it wants to be woken ([`ReadWake::want`]);
//! 2. it checks again whether it can go on;
//! 3. only then does it wait ([`ReadWake::wait`], or the wake's descriptor
//!    in its own ring).
//!
//! Whoever makes it able to go on does so first and raises the wake after
//! ([`ReadWake::raise`]). An event before step 1 is seen by step 2; one
//! after it raises the wake. A raise is a hint, not a grant: the task
//! checks again when woken, since another may have taken what was freed.
//!
//! A raise while the task does not want one costs one atomic load.

#![allow(unsafe_code)]

use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};

/// One read task's wake.
pub(crate) struct ReadWake {
    /// Readable while the wake is raised.
    raised: PipeReader,
    raise: PipeWriter,
    /// Whether the task is waiting, or about to.
    wanted: AtomicBool,
}

/// Which of two things a task waited on came first.
#[cfg(not(target_os = "linux"))]
pub(crate) enum Ready {
    /// The wake was raised (and is lowered again).
    Raised,
    /// The other descriptor is readable.
    Other,
}

impl ReadWake {
    /// A wake nobody wants yet.
    ///
    /// # Errors
    ///
    /// When the process has no descriptors left for it.
    pub fn new() -> io::Result<Arc<Self>> {
        let (raised, raise) = io::pipe()?;
        // Neither end ever blocks: a raise onto a wake already raised is
        // dropped, and lowering reads until there is nothing.
        for end in [raised.as_fd(), raise.as_fd()] {
            let flags = fcntl_getfl(end)?;
            fcntl_setfl(end, flags | OFlags::NONBLOCK)?;
        }
        Ok(Arc::new(Self { raised, raise, wanted: AtomicBool::new(false) }))
    }

    /// The task says whether it is waiting, or about to. It says so
    /// before its last check of what it waits for.
    pub fn want(&self, wanted: bool) {
        self.wanted.store(wanted, Ordering::SeqCst);
    }

    /// Something the task may be waiting for has happened. Called after
    /// it has: by any thread, as often as it likes.
    pub fn raise(&self) {
        if !self.wanted.load(Ordering::SeqCst) {
            return;
        }
        loop {
            match (&self.raise).write(&[1]) {
                // Full: raised already, many times over.
                Ok(_) => return,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => {
                    tracing::error!(%error, "read wake: not raised");
                    return;
                }
            }
        }
    }

    /// The descriptor that is readable while the wake is raised, for a
    /// task that waits for it in its own ring.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.raised.as_fd()
    }

    /// Lower the wake.
    pub fn clear(&self) {
        let mut taken = [0u8; 64];
        loop {
            match (&self.raised).read(&mut taken) {
                // A full read: more may be left.
                Ok(read) if read == taken.len() => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                // A short read, or nothing left to read: lowered.
                Ok(_) | Err(_) => return,
            }
        }
    }

    /// Wait until the wake is raised, then lower it.
    pub fn wait(&self) {
        let _ = self.poll(None, -1);
        self.clear();
    }

    /// Wait until the wake is raised or `other` is readable, whichever is
    /// first; a raised wake is lowered.
    #[cfg(not(target_os = "linux"))]
    pub fn wait_or(&self, other: BorrowedFd<'_>) -> Ready {
        if self.poll(Some(other.as_raw_fd()), -1) {
            self.clear();
            Ready::Raised
        } else {
            Ready::Other
        }
    }

    /// Whether the wake is raised now.
    #[cfg(test)]
    pub fn is_raised(&self) -> bool {
        self.poll(None, 0)
    }

    /// Wait up to `timeout_ms` (forever when negative) for the wake, or
    /// for `other` to be readable; whether it was the wake.
    fn poll(&self, other: Option<RawFd>, timeout_ms: libc::c_int) -> bool {
        let readable = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds = [readable(self.raised.as_raw_fd()), readable(other.unwrap_or(-1))];
        loop {
            // SAFETY: `fds` is two initialised entries, valid for the
            // call; a negative descriptor is one poll(2) ignores.
            let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout_ms) };
            if ready >= 0 {
                return fds[0].revents != 0;
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                // Never expected: both descriptors are open and ours. The
                // caller checks again, as it does after any wake.
                tracing::error!(%error, "read wake: wait failed");
                return true;
            }
        }
    }
}

/// A read task takes its turn in a queue of awaiting takers by polling
/// with a waker made of its wake: being woken is the wake being raised.
impl std::task::Wake for ReadWake {
    fn wake(self: Arc<Self>) {
        self.raise();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.raise();
    }
}

impl std::fmt::Debug for ReadWake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadWake").field("wanted", &self.wanted.load(Ordering::SeqCst)).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raise_nobody_wants_raises_nothing() {
        let wake = ReadWake::new().unwrap();
        wake.raise();
        assert!(!wake.is_raised());
    }

    #[test]
    fn a_wanted_raise_stays_raised_until_it_is_lowered() {
        let wake = ReadWake::new().unwrap();
        wake.want(true);
        wake.raise();
        assert!(wake.is_raised());
        assert!(wake.is_raised(), "looking does not lower it");
        wake.clear();
        assert!(!wake.is_raised());
    }

    #[test]
    fn any_number_of_raises_is_one_wake() {
        let wake = ReadWake::new().unwrap();
        wake.want(true);
        // More than a pipe holds: none of them blocks.
        for _ in 0..200_000 {
            wake.raise();
        }
        wake.wait();
        assert!(!wake.is_raised());
    }

    #[test]
    fn a_wait_ends_at_a_raise_from_another_thread() {
        let wake = ReadWake::new().unwrap();
        wake.want(true);
        // No ordering between the two is arranged: the wait ends whether
        // the raise comes before it or during it.
        let raiser = std::thread::spawn({
            let wake = Arc::clone(&wake);
            move || wake.raise()
        });
        wake.wait();
        raiser.join().unwrap();
        assert!(!wake.is_raised());
    }

    #[test]
    fn a_task_that_stops_wanting_is_no_longer_raised() {
        let wake = ReadWake::new().unwrap();
        wake.want(true);
        wake.want(false);
        wake.raise();
        assert!(!wake.is_raised());
    }
}
