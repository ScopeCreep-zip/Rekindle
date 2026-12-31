//! A letter on every pane, to go to one. They are made for the panes as they
//! are on screen, and are of no use once those change.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use rekindle_workspace::layout::PaneId;
use rekindle_workspace::session::Revision;

use crate::tokens::{State, Theme};

/// The home row first.
const LETTERS: &str = "asdfghjklqwertyuiopzxcvbnm";

#[derive(Debug)]
pub struct Labels {
    revision: Revision,
    stage: Rect,
    panes: Vec<(char, PaneId)>,
}

impl Labels {
    #[must_use]
    pub fn new(revision: Revision, stage: Rect, panes: &[PaneId]) -> Self {
        Self {
            revision,
            stage,
            panes: LETTERS.chars().zip(panes.iter().copied()).collect(),
        }
    }

    /// Whether they are still the labels of what is on screen.
    #[must_use]
    pub fn fits(&self, revision: Revision, stage: Rect) -> bool {
        self.revision == revision && self.stage == stage
    }

    /// The pane that `typed` names. A letter that names none is a slip.
    #[must_use]
    pub fn pane(&self, typed: char) -> Option<PaneId> {
        self.panes
            .iter()
            .find_map(|(letter, pane)| (*letter == typed).then_some(*pane))
    }

    /// Draw each letter in the middle of its pane. Those of panes that are
    /// not on screen are listed on the first that is.
    pub fn draw(&self, on_screen: &[(PaneId, Rect)], theme: &Theme, buffer: &mut Buffer) {
        // A letter is a filled cell, so it reads over whatever is under it.
        let style = theme
            .state(State::Focused)
            .patch(theme.weight(Modifier::REVERSED));
        let mut hidden = Vec::new();
        for (letter, pane) in &self.panes {
            match on_screen.iter().find(|(shown, _)| shown == pane) {
                Some((_, area)) => {
                    let x = area.x + area.width / 2;
                    let y = area.y + area.height / 2;
                    buffer.set_string(x.saturating_sub(1), y, format!(" {letter} "), style);
                }
                None => hidden.push(letter.to_string()),
            }
        }
        if let (false, Some((_, area))) = (hidden.is_empty(), on_screen.first()) {
            let text = format!(" hidden: {} ", hidden.join(" "));
            buffer.set_string(area.x + 1, area.y + 1, text, style);
        }
    }
}
