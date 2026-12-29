//! Tells a paste from typing on a terminal that does not mark one. Without
//! this a pasted newline is Enter, and sends half a message.
//!
//! Characters that follow each other faster than anyone types are held until
//! they stop, then given on as one paste, or as keys when there were few.

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio::time::Instant;

/// The longest time between two characters of one paste. Slower bursts occur
/// on Windows.
const PASTE_GAP: Duration = Duration::from_millis(if cfg!(windows) { 60 } else { 8 });
/// How many characters in a row are a paste.
const FEWEST: usize = 3;
/// How long after a paste Enter still belongs to it.
const ENTER_BELONGS: Duration = Duration::from_millis(120);

/// What came in: one key, or a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Key(KeyEvent),
    Paste(String),
}

#[derive(Debug, Default)]
pub struct Burst {
    held: Vec<(KeyEvent, char)>,
    /// When the last held key came.
    last: Option<Instant>,
    /// Until when Enter is a newline of the paste before it.
    enter_belongs_until: Option<Instant>,
}

impl Burst {
    /// Take a key press. What it returns can be handled now.
    pub fn press(&mut self, key: KeyEvent, now: Instant) -> Vec<Input> {
        let mut ready = if self.due().is_some_and(|due| due <= now) {
            self.release(now)
        } else {
            Vec::new()
        };
        match typed(key) {
            Some('\n') if self.enter_belongs_until.is_some_and(|until| now <= until) => {
                ready.push(Input::Paste("\n".into()));
            }
            Some(character) => {
                self.held.push((key, character));
                self.last = Some(now);
            }
            None => {
                ready.extend(self.release(now));
                self.enter_belongs_until = None;
                ready.push(Input::Key(key));
            }
        }
        ready
    }

    /// When [`Self::release`] has something, if no key comes before.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        self.last.map(|last| last + PASTE_GAP)
    }

    /// Give on what is held.
    pub fn release(&mut self, now: Instant) -> Vec<Input> {
        self.last = None;
        let held = std::mem::take(&mut self.held);
        if held.len() < FEWEST {
            return held.into_iter().map(|(key, _)| Input::Key(key)).collect();
        }
        self.enter_belongs_until = Some(now + ENTER_BELONGS);
        vec![Input::Paste(
            held.into_iter().map(|(_, character)| character).collect(),
        )]
    }
}

/// The character a key would stand for in a paste.
fn typed(key: KeyEvent) -> Option<char> {
    if !(key.modifiers - KeyModifiers::SHIFT).is_empty() {
        return None;
    }
    match key.code {
        KeyCode::Char(character) => Some(character),
        KeyCode::Enter => Some('\n'),
        KeyCode::Tab => Some('\t'),
        _ => None,
    }
}

#[cfg(test)]
#[path = "paste_tests.rs"]
mod tests;
