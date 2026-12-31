//! The frames of the panels, for the look that draws them: which cells hold
//! a line, and what is written in a line. Panels mark their edges, a seam
//! two panels share is marked twice and is one line, and a last pass gives
//! every cell the joint its neighbours make.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;

use super::footer::Hint;
use crate::text::width;
use crate::tokens::{Glyph, Theme, Token};

/// The lines of one frame, and what rides in them.
pub struct Frames {
    area: Rect,
    lined: Vec<bool>,
    /// The panel that has the keys, frame included: its lines are in the
    /// ring's tone.
    ring: Option<Rect>,
    /// What is written over a line, drawn after every line is.
    labels: Vec<(Position, String, Style)>,
}

impl Frames {
    /// No line yet, anywhere in `area`.
    #[must_use]
    pub fn new(area: Rect) -> Self {
        let cells = usize::from(area.width).saturating_mul(usize::from(area.height));
        Self {
            area,
            lined: vec![false; cells],
            ring: None,
            labels: Vec::new(),
        }
    }

    /// Where the cell is held, when it is in the area.
    fn at(&self, x: u16, y: u16) -> Option<usize> {
        let inside = self.area.contains(Position { x, y });
        let (column, row) = (x.checked_sub(self.area.x)?, y.checked_sub(self.area.y)?);
        inside.then(|| usize::from(row) * usize::from(self.area.width) + usize::from(column))
    }

    fn mark(&mut self, x: u16, y: u16) {
        if let Some(cell) = self.at(x, y).and_then(|at| self.lined.get_mut(at)) {
            *cell = true;
        }
    }

    fn is_lined(&self, x: Option<u16>, y: Option<u16>) -> bool {
        let at = x.zip(y).and_then(|(x, y)| self.at(x, y));
        at.and_then(|at| self.lined.get(at))
            .copied()
            .unwrap_or(false)
    }

    /// A line along row `y`, from column `from` up to `to`.
    pub fn row(&mut self, y: u16, from: u16, to: u16) {
        for x in from..to {
            self.mark(x, y);
        }
    }

    /// A line down column `x`, from row `from` up to `to`.
    pub fn column(&mut self, x: u16, from: u16, to: u16) {
        for y in from..to {
            self.mark(x, y);
        }
    }

    /// The whole frame of `panel`, which holds it.
    pub fn around(&mut self, panel: Rect) {
        if panel.is_empty() {
            return;
        }
        let (right, bottom) = (panel.right(), panel.bottom());
        self.row(panel.y, panel.x, right);
        self.row(bottom.saturating_sub(1), panel.x, right);
        self.column(panel.x, panel.y, bottom);
        self.column(right.saturating_sub(1), panel.y, bottom);
    }

    /// `panel`, frame included, has the keys.
    pub fn ring(&mut self, panel: Rect) {
        self.ring = Some(panel);
    }

    /// Write `text` from `at`, over whatever line is there.
    pub fn label(&mut self, at: Position, text: impl Into<String>, style: Style) {
        self.labels.push((at, text.into(), style));
    }

    /// Write what can be done in the panel that has the keys into its
    /// bottom edge, each whole or not at all, with a mark when some are
    /// not shown.
    pub fn actions(&mut self, hints: &[Hint], theme: &Theme) {
        let Some(ring) = self.ring else {
            return;
        };
        let y = ring.bottom().saturating_sub(1);
        // A cell of line is left at each end, and one between two actions.
        let mut x = ring.x.saturating_add(2);
        let end = ring.right().saturating_sub(2);
        for hint in hints {
            let keys = format!(" {}", hint.keys);
            let label = format!(" {} ", hint.action.label());
            let (named, said) = (width(&keys).0, width(&label).0);
            let next = x.saturating_add(named).saturating_add(said);
            if next > end {
                if x < end {
                    let mark = theme.glyph(Glyph::Cut);
                    self.label(Position { x, y }, mark, theme.text(Token::Muted));
                }
                return;
            }
            self.label(Position { x, y }, keys, theme.text(Token::Accent));
            let after = x.saturating_add(named);
            self.label(Position { x: after, y }, label, theme.text(Token::Muted));
            x = next.saturating_add(1);
        }
    }

    /// Whether the cell is on the frame of the panel that has the keys.
    fn in_ring(&self, x: u16, y: u16) -> bool {
        self.ring.is_some_and(|ring| {
            let on_row = y == ring.y || y.saturating_add(1) == ring.bottom();
            let on_column = x == ring.x || x.saturating_add(1) == ring.right();
            ring.contains(Position { x, y }) && (on_row || on_column)
        })
    }

    /// Draw every line as the joint its neighbours make, then every label.
    pub fn draw(&self, theme: &Theme, buffer: &mut Buffer) {
        let visible = self.area.intersection(*buffer.area());
        for y in visible.top()..visible.bottom() {
            for x in visible.left()..visible.right() {
                if !self.is_lined(Some(x), Some(y)) {
                    continue;
                }
                let to = [
                    (self.is_lined(Some(x), y.checked_sub(1)), Glyph::UP),
                    (self.is_lined(Some(x), y.checked_add(1)), Glyph::DOWN),
                    (self.is_lined(x.checked_sub(1), Some(y)), Glyph::LEFT),
                    (self.is_lined(x.checked_add(1), Some(y)), Glyph::RIGHT),
                ];
                let joint: u8 = to.iter().filter(|(on, _)| *on).map(|(_, bit)| bit).sum();
                let token = if self.in_ring(x, y) {
                    Token::Ring
                } else {
                    Token::Line
                };
                let mark = theme.glyph(Glyph::Joint(joint));
                buffer.set_string(x, y, mark, theme.text(token));
            }
        }
        for (at, text, style) in &self.labels {
            if visible.contains(*at) {
                buffer.set_stringn(
                    at.x,
                    at.y,
                    text,
                    usize::from(visible.right() - at.x),
                    *style,
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;
