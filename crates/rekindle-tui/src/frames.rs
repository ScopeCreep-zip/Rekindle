//! When to draw. Any number of requests become one frame, at the earliest
//! time asked for, and an idle client draws nothing.

use std::time::Duration;

use tokio::time::Instant;

#[derive(Debug)]
pub struct Frames {
    next: Option<Instant>,
    drawn: Option<Instant>,
    /// The shortest time between two frames.
    interval: Duration,
}

impl Frames {
    /// At most `rate` frames in a second.
    #[must_use]
    pub fn new(rate: f64) -> Self {
        Self {
            next: None,
            drawn: None,
            interval: Duration::from_secs_f64(rate.recip()),
        }
    }

    /// Something changed.
    pub fn soon(&mut self) {
        self.at(Instant::now());
    }

    /// Something shown changes by itself at `when`.
    pub fn at(&mut self, when: Instant) {
        let when = self
            .drawn
            .map_or(when, |drawn| when.max(drawn + self.interval));
        self.next = Some(self.next.map_or(when, |next| next.min(when)));
    }

    /// Wait until the next frame is due. Dropping this future loses nothing.
    pub async fn due(&mut self) {
        match self.next {
            Some(next) => tokio::time::sleep_until(next).await,
            None => std::future::pending().await,
        }
        self.next = None;
        self.drawn = Some(Instant::now());
    }
}

#[cfg(test)]
#[path = "frames_tests.rs"]
mod tests;
