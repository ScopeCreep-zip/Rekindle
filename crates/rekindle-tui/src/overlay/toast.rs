//! Short news in the corner. What only informs goes by itself; a warning or
//! an error stays until escape takes it away.

use std::collections::VecDeque;
use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::{Block, Clear, Widget};
use tokio::time::Instant;

use crate::text::{wrap, Safe};
use crate::theme::ThemeManager;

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
            Self::Info => "info",
            Self::Done => "done",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }

    const fn style(self) -> &'static str {
        match self {
            Self::Info => "info_style",
            Self::Done => "success_style",
            Self::Warning => "warning_style",
            Self::Error => "error_style",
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

    pub fn draw(&self, theme: &ThemeManager, screen: Rect, buffer: &mut Buffer) {
        let width = TOAST_WIDTH.min(screen.width.saturating_sub(2));
        let mut y = screen.y + 1;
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
            Clear.render(area, buffer);
            let block = Block::bordered()
                .border_set(*theme.lines())
                .title(format!(" {} ", toast.level.label()))
                .border_style(theme.style(toast.level.style()));
            let inside = block.inner(area);
            block.render(area, buffer);
            for (row, range) in (inside.top()..inside.bottom()).zip(lines) {
                let line = text.get(range).unwrap_or_default().to_owned();
                Line::raw(line).render(
                    Rect {
                        y: row,
                        height: 1,
                        ..inside
                    },
                    buffer,
                );
            }
            y += height;
        }
    }
}

#[cfg(test)]
#[path = "toast_tests.rs"]
mod tests;
