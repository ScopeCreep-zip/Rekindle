//! Reading the terminal while the client runs: what the person does comes
//! out as events, and what the terminal says is kept here for the session,
//! which is the one that writes to it.

use std::collections::VecDeque;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use crossterm::event::Event;
use futures_util::Stream;
use parking_lot::Mutex;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::Notify;

use super::read::{Decoder, Incoming};
use super::reply::Reply;
use super::watch::{Signal, Watch};

/// The terminal's own text colour, then its ground.
pub type Colours = ([u8; 3], [u8; 3]);

/// What tending the terminal found.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tended {
    /// The terminal's own colours, when they are not the ones last told.
    pub colours: Option<Colours>,
    /// How long until the terminal is to be tended again; `None` while
    /// nothing is owed.
    pub wake: Option<Duration>,
}

/// What is known of the terminal's colours, and when it is asked again.
#[derive(Debug)]
pub(super) struct Follow {
    watch: Watch,
    text: Option<[u8; 3]>,
    ground: Option<[u8; 3]>,
    /// The colours last handed to the client.
    told: Option<Colours>,
    /// Colours that are not the ones last told, until they are taken.
    fresh: Option<Colours>,
}

impl Follow {
    pub(super) const fn new(known: Option<Colours>, now: Duration) -> Self {
        Self {
            watch: Watch::new(now),
            text: None,
            ground: None,
            told: known,
            fresh: None,
        }
    }

    /// Take one thing the terminal said at `now`. Returns whether the
    /// session has something to do about it.
    fn said(&mut self, reply: &Reply, now: Duration) -> bool {
        match reply {
            Reply::ColoursChanged => {
                self.watch.on(Signal::Reported, now);
                true
            }
            Reply::Foreground(text) => {
                self.text = Some(*text);
                self.pair()
            }
            Reply::Background(ground) => {
                self.ground = Some(*ground);
                self.pair()
            }
            Reply::Rendition(_)
            | Reply::Keyboard
            | Reply::Mode { .. }
            | Reply::CellPixels(..)
            | Reply::Version(_)
            | Reply::Graphics
            | Reply::Fence => false,
        }
    }

    /// Both answers to one question are in: they are news when they are
    /// not what was last told.
    fn pair(&mut self) -> bool {
        let (Some(text), Some(ground)) = (self.text, self.ground) else {
            return false;
        };
        (self.text, self.ground) = (None, None);
        let now = Some((text, ground));
        if now == self.told {
            return false;
        }
        self.fresh = now;
        true
    }

    /// Take one thing the person did at `now`.
    fn did(&mut self, event: &Event, now: Duration) {
        let signal = match event {
            Event::FocusGained => Signal::FocusBack,
            Event::Key(_) | Event::Mouse(_) | Event::Paste(_) => Signal::Input,
            Event::FocusLost | Event::Resize(..) => return,
        };
        self.watch.on(signal, now);
    }

    /// What the session does at `now`: whether it asks the terminal its
    /// colours again, and what it reports.
    pub(super) fn tend(&mut self, now: Duration) -> (bool, Tended) {
        let ask = self.watch.due(now);
        let colours = self.fresh.take();
        if colours.is_some() {
            self.told = colours;
        }
        let wake = self.watch.wake().map(|due| due.saturating_sub(now));
        (ask, Tended { colours, wake })
    }
}

/// What a read of the terminal gave: the bytes, and whether more wait.
pub(super) type Read = io::Result<(Vec<u8>, bool)>;

/// The events of the terminal, in the order the person made them.
pub(super) struct Events {
    /// The terminal's bytes as they arrive.
    reads: UnboundedReceiver<Read>,
    /// The terminal's size, each time it changed.
    sizes: UnboundedReceiver<(u16, u16)>,
    decoder: Decoder,
    ready: VecDeque<Event>,
    /// Where what the terminal says is kept.
    follow: Arc<Mutex<Follow>>,
    /// Told when what it said leaves the session something to do.
    woke: Arc<Notify>,
    opened: Instant,
}

impl Events {
    /// `typed` is what the person typed before this began: it comes first.
    pub(super) fn new(
        typed: &[u8],
        reads: UnboundedReceiver<Read>,
        sizes: UnboundedReceiver<(u16, u16)>,
        follow: Arc<Mutex<Follow>>,
        woke: Arc<Notify>,
        opened: Instant,
    ) -> Self {
        let mut events = Self {
            reads,
            sizes,
            decoder: Decoder::default(),
            ready: VecDeque::new(),
            follow,
            woke,
            opened,
        };
        events.take(typed, false);
        events
    }

    fn take(&mut self, bytes: &[u8], more: bool) {
        let now = self.opened.elapsed();
        let mut tell = false;
        for incoming in self.decoder.feed(bytes, more) {
            match incoming {
                Incoming::Reply(reply) => tell |= self.follow.lock().said(&reply, now),
                // An event the event type cannot name is not one.
                Incoming::Event(event) => {
                    if let Ok(event) = terminput_crossterm::to_crossterm(event) {
                        self.follow.lock().did(&event, now);
                        self.ready.push_back(event);
                    }
                }
            }
        }
        if tell {
            self.woke.notify_one();
        }
    }
}

impl Stream for Events {
    type Item = io::Result<Event>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Poll::Ready(Some(Ok(event)));
            }
            // A size is told from now on or not at all: its end is no end.
            if let Poll::Ready(Some((columns, rows))) = self.sizes.poll_recv(context) {
                return Poll::Ready(Some(Ok(Event::Resize(columns, rows))));
            }
            match self.reads.poll_recv(context) {
                Poll::Ready(Some(Ok((bytes, more)))) => self.take(&bytes, more),
                Poll::Ready(Some(Err(gone))) => return Poll::Ready(Some(Err(gone))),
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

#[cfg(test)]
#[path = "follow_tests.rs"]
mod tests;
