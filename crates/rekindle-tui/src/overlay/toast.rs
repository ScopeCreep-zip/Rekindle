//! Short news in the corner. What only informs goes by itself; a warning or
//! an error stays until escape takes it away.

use std::collections::VecDeque;
use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::Widget;
use tokio::time::Instant;

use super::surface;
use crate::a11y::{Node, Role};
use crate::pane::list::wrap;
use crate::text::Safe;
use crate::tokens::{State, Theme, Token};

const STAYS: Duration = Duration::from_secs(4);
/// The same news within this time is one.
const SAME: Duration = Duration::from_secs(2);
const MOST_TOASTS: usize = 3;
const TOAST_WIDTH: u16 = 44;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Done,
    Warning,
    Error,
}

impl Level {
    /// Said in words as well as in colour.
    const fn label(self) -> &'static str {
        match self {
            Self::Info => crate::words::news::INFORMATION,
            Self::Done => crate::words::news::DONE,
            Self::Warning => crate::words::news::WARNING,
            Self::Error => crate::words::news::ERROR,
        }
    }

    /// The tone of its words. Only what went well, a warning and an error
    /// have one; plain news is in the body's.
    const fn token(self) -> Token {
        match self {
            Self::Info => Token::Body,
            Self::Done => Token::Success,
            Self::Warning => Token::Warning,
            Self::Error => Token::Error,
        }
    }

    const fn goes(self) -> bool {
        matches!(self, Self::Info | Self::Done)
    }
}

struct Toast {
    text: Safe,
    level: Level,
    since: Instant,
}

/// The newest first.
#[derive(Default)]
pub struct Toasts(VecDeque<Toast>);

impl Toasts {
    pub fn say(&mut self, level: Level, text: &str, now: Instant) {
        let text = Safe::block(text);
        let said = |held: &Toast| held.text == text && now.duration_since(held.since) < SAME;
        if self.0.iter().any(said) {
            return;
        }
        self.0.push_front(Toast {
            text,
            level,
            since: now,
        });
        self.0.truncate(MOST_TOASTS);
    }

    /// Take away the ones whose time is over. Returns when the next one goes.
    pub fn expire(&mut self, now: Instant) -> Option<Instant> {
        self.0
            .retain(|toast| !toast.level.goes() || now < toast.since + STAYS);
        self.0
            .iter()
            .filter(|toast| toast.level.goes())
            .map(|toast| toast.since + STAYS)
            .min()
    }

    /// Take away the oldest. Returns whether there was one.
    pub fn dismiss(&mut self) -> bool {
        self.0.pop_back().is_some()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Every notice as a node, the newest first. News and what went well
    /// wait their turn to be said; a warning or an error is said at once.
    #[must_use]
    pub fn nodes(&self) -> Vec<Node> {
        self.0
            .iter()
            .enumerate()
            .map(|(at, toast)| {
                let role = if toast.level.goes() {
                    Role::Status
                } else {
                    Role::Alert
                };
                let mut node = Node::new(format!("notice{at}"), role, toast.level.label());
                node.value = Some(toast.text.as_str().to_owned());
                node
            })
            .collect()
    }

    /// Draw each over the corner of `screen`. Returns the cells each took.
    pub fn draw(&self, theme: &Theme, screen: Rect, buffer: &mut Buffer) -> Vec<Rect> {
        let width = TOAST_WIDTH.min(screen.width.saturating_sub(2));
        let mut y = screen.y + 1;
        let mut taken = Vec::new();
        for toast in &self.0 {
            let text = toast.text.as_str();
            let lines = wrap(text, usize::from(width.saturating_sub(2)));
            let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
            if y.saturating_add(height) > screen.bottom() {
                break;
            }
            let area = Rect {
                x: screen.right().saturating_sub(width + 1),
                y,
                width,
                height,
            };
            // Its level is the word on its rule, and the tone of its text.
            let inside = surface(toast.level.label(), "", State::Rest, theme, area, buffer);
            let style = theme.text(toast.level.token());
            for (row, range) in (inside.top()..inside.bottom()).zip(lines) {
                let line = text.get(range).unwrap_or_default().to_owned();
                Line::styled(line, style).render(
                    Rect {
                        y: row,
                        height: 1,
                        ..inside
                    },
                    buffer,
                );
            }
            taken.push(area);
            y += height;
        }
        taken
    }
}

#[cfg(test)]
#[path = "toast_tests.rs"]
mod tests;
