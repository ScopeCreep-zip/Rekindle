//! `Session::events`. Unix: a thread reads `/dev/tty` and `Decoder` splits
//! replies from input. Elsewhere: crossterm's `EventStream`.

use std::io;

use crossterm::event::Event;
use futures_util::Stream;

use super::session::Session;

#[cfg(unix)]
impl Session {
    /// Return the terminal's input as events. Yield first the bytes typed
    /// during the start-up exchange. Call once: a second reader of
    /// `/dev/tty` splits the input between the two.
    ///
    /// # Errors
    /// Opening `/dev/tty` or registering for terminal signals fails.
    pub fn events(&mut self) -> io::Result<impl Stream<Item = io::Result<Event>> + Unpin> {
        use std::io::Read as _;
        use std::sync::Arc;

        use rustix::event::{poll, PollFd, PollFlags, Timespec};
        use tokio::signal::unix::{signal, SignalKind};
        use tokio::sync::mpsc::unbounded_channel;

        let typed = std::mem::take(&mut self.typed);
        let mut continued = signal(SignalKind::from_raw(rustix::process::Signal::CONT.as_raw()))?;
        let resumed = Arc::clone(&self.resumed);
        let woke = Arc::clone(&self.woke);
        self.continued = Some(tokio::spawn(async move {
            while continued.recv().await.is_some() {
                resumed.store(true, std::sync::atomic::Ordering::Release);
                woke.notify_one();
            }
        }));
        let (bytes, reads) = unbounded_channel();
        let mut tty = std::fs::File::open("/dev/tty")?;
        // Detached: the thread blocks in `read` until the process exits.
        std::thread::Builder::new()
            .name("terminal-reader".to_owned())
            .spawn(move || {
                loop {
                    let mut chunk = vec![0; 4096];
                    let read = match tty.read(&mut chunk) {
                        Ok(0) => return,
                        Ok(read) => read,
                        Err(interrupted) if interrupted.kind() == io::ErrorKind::Interrupted => {
                            continue;
                        }
                        Err(gone) => {
                            // A closed channel means the stream was dropped.
                            let _ = bytes.send(Err(gone));
                            return;
                        }
                    };
                    chunk.truncate(read);
                    // Zero timeout: report readiness without blocking.
                    let more = {
                        let mut fds = [PollFd::new(&tty, PollFlags::IN)];
                        poll(&mut fds, Some(&Timespec::default())).is_ok_and(|ready| ready > 0)
                    };
                    if bytes.send(Ok((chunk, more))).is_err() {
                        return;
                    }
                }
            })?;
        let (size, sizes) = unbounded_channel();
        let mut changed = signal(SignalKind::window_change())?;
        tokio::spawn(async move {
            while changed.recv().await.is_some() {
                let Ok(now) = crossterm::terminal::size() else {
                    continue;
                };
                if size.send(now).is_err() {
                    return;
                }
            }
        });
        Ok(super::follow::Events::new(
            &typed,
            reads,
            sizes,
            Arc::clone(&self.follow),
            Arc::clone(&self.woke),
            self.opened,
        ))
    }
}

#[cfg(not(unix))]
impl Session {
    /// Return the console's input as events, from crossterm's reader.
    ///
    /// # Errors
    /// Never. The `Result` matches the unix signature.
    pub fn events(&mut self) -> io::Result<impl Stream<Item = io::Result<Event>> + Unpin> {
        Ok(crossterm::event::EventStream::new())
    }
}
