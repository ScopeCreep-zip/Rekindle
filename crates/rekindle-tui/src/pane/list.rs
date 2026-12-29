//! The one list: the sidebar, members, threads, activity, pickers and pages
//! are all this. What is chosen is kept by what it is, never by its row, so
//! rows that come and go do not move the choice.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use rekindle_types::attention::{Badge, Rank, Unread};
use rekindle_workspace::session::SessionId;
use rekindle_workspace::target::Target;

use crate::input::action::Action;
use crate::text::{fit, width};
use crate::theme::ThemeManager;

/// Where a cursor goes in a list or a timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Next,
    Previous,
    /// By this part of what is on screen: 1 is a page, 2 half of one.
    PageDown(usize),
    PageUp(usize),
    First,
    Last,
    /// The first message not read yet; a list has none and stays.
    FirstUnread,
}

impl Move {
    /// The movement `action` makes, when it makes one.
    #[must_use]
    pub const fn of(action: Action) -> Option<Self> {
        Some(match action {
            Action::Next => Self::Next,
            Action::Previous => Self::Previous,
            Action::HalfPageDown => Self::PageDown(2),
            Action::HalfPageUp => Self::PageUp(2),
            Action::PageDown => Self::PageDown(1),
            Action::PageUp => Self::PageUp(1),
            Action::First => Self::First,
            Action::Last => Self::Last,
            Action::FirstUnread => Self::FirstUnread,
            _ => return None,
        })
    }

    /// Where it leads from `at`, with `last` the last place and `shown` how
    /// many are on screen.
    #[must_use]
    pub fn from(self, at: usize, last: usize, shown: usize) -> usize {
        let page = |part: usize| (shown / part).max(1);
        match self {
            Self::Next => (at + 1).min(last),
            Self::Previous => at.saturating_sub(1),
            Self::PageDown(part) => (at + page(part)).min(last),
            Self::PageUp(part) => at.saturating_sub(page(part)),
            Self::First => 0,
            Self::Last => last,
            Self::FirstUnread => at,
        }
    }
}

/// Something that can be chosen, wherever it is listed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Item {
    Open(Target),
    /// A community to open a tab for.
    Community(String),
    Session(SessionId),
    /// A heading that shows or hides what is under it.
    Fold(String),
    /// A friend request, by who asks.
    Request(String),
    /// A group we are invited to.
    Invite(String),
    Member {
        community: String,
        pseudonym: String,
    },
    Run(Action),
    /// A row of a page, by its position there.
    Entry(usize),
}

/// One line of a list, or two when it has a detail.
#[derive(Debug, Clone, Default)]
pub struct Row {
    /// What choosing it chooses; none for a line that only says something.
    pub item: Option<Item>,
    pub indent: u16,
    pub text: String,
    /// At the right end, after the unread badge.
    pub right: String,
    pub unread: Unread,
    pub detail: Option<String>,
    pub heading: bool,
    /// It is not here now: offline, closed or refused.
    pub dim: bool,
}

impl Row {
    #[must_use]
    pub fn new(item: Item, text: impl Into<String>) -> Self {
        Self {
            item: Some(item),
            text: text.into(),
            ..Self::default()
        }
    }

    /// A line that cannot be chosen.
    #[must_use]
    pub fn note(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            dim: true,
            ..Self::default()
        }
    }

    fn height(&self) -> u16 {
        1 + u16::from(self.detail.is_some())
    }
}

/// A count as it is shown everywhere: `@` marks mentions.
#[must_use]
pub fn badge(unread: Unread) -> String {
    match unread.badge() {
        None => String::new(),
        Some(Badge {
            rank: Rank::Mention,
            count,
        }) => format!("@{count}"),
        Some(Badge {
            rank: Rank::Direct | Rank::Message,
            count,
        }) => count.to_string(),
    }
}

/// One pane's place in a list.
#[derive(Debug, Clone, Default)]
pub struct List {
    selected: Option<Item>,
    /// The first row on screen.
    first: usize,
    shown: Vec<(u16, u16, Item)>,
}

impl List {
    /// The row chosen: the first there is until one was, and again when that
    /// one is gone.
    fn at(&self, rows: &[Row]) -> Option<usize> {
        let held = self
            .selected
            .as_ref()
            .and_then(|held| rows.iter().position(|row| row.item.as_ref() == Some(held)));
        held.or_else(|| rows.iter().position(|row| row.item.is_some()))
    }

    #[must_use]
    pub fn selected<'a>(&self, rows: &'a [Row]) -> Option<&'a Item> {
        rows.get(self.at(rows)?)?.item.as_ref()
    }

    /// Choose the first row again, for rows that answer another question.
    pub fn restart(&mut self) {
        self.selected = None;
        self.first = 0;
    }

    pub fn go(&mut self, to: Move, rows: &[Row]) {
        let choices: Vec<&Item> = rows.iter().filter_map(|row| row.item.as_ref()).collect();
        let Some(last) = choices.len().checked_sub(1) else {
            return;
        };
        let held = self.selected(rows);
        let at = choices
            .iter()
            .position(|item| Some(*item) == held)
            .unwrap_or_default();
        let to = to.from(at, last, self.shown.len());
        self.selected = Some(choices[to].clone());
    }

    /// Choose what is drawn in screen row `y`.
    pub fn click(&mut self, y: u16) -> Option<Item> {
        let (.., item) = self
            .shown
            .iter()
            .find(|(top, height, _)| (*top..top + height).contains(&y))?;
        self.selected = Some(item.clone());
        self.selected.clone()
    }

    /// The screen row of what is chosen: the first one until something was.
    #[must_use]
    pub fn cursor_row(&self) -> Option<u16> {
        let chosen =
            |(.., item): &&(u16, u16, Item)| self.selected.as_ref().is_none_or(|held| held == item);
        self.shown.iter().find(chosen).map(|(top, ..)| *top)
    }

    pub fn draw(
        &mut self,
        rows: &[Row],
        focused: bool,
        theme: &ThemeManager,
        area: Rect,
        buffer: &mut Buffer,
    ) {
        self.shown.clear();
        let chosen = self.at(rows);
        self.first = self.first_row(rows, chosen, area.height);
        let mut y = area.top();
        for (at, row) in rows.iter().enumerate().skip(self.first) {
            if y >= area.bottom() {
                break;
            }
            let height = row.height().min(area.bottom() - y);
            let place = Rect { y, height, ..area };
            draw_row(row, chosen == Some(at), focused, theme, place, buffer);
            if let Some(item) = &row.item {
                self.shown.push((y, height, item.clone()));
            }
            y += height;
        }
    }

    /// The first row to draw so that the one chosen is on screen, moving as
    /// little as it can.
    fn first_row(&self, rows: &[Row], chosen: Option<usize>, height: u16) -> usize {
        let first = self.first.min(rows.len().saturating_sub(1));
        let Some(chosen) = chosen else {
            return first;
        };
        if chosen <= first {
            // A heading above the first choice belongs to it.
            return chosen - usize::from(chosen > 0 && rows[chosen - 1].item.is_none());
        }
        let mut left = height;
        let mut lowest = chosen;
        for at in (0..=chosen).rev() {
            let Some(rest) = left.checked_sub(rows[at].height()) else {
                break;
            };
            (left, lowest) = (rest, at);
        }
        first.max(lowest)
    }
}

fn draw_row(
    row: &Row,
    chosen: bool,
    focused: bool,
    theme: &ThemeManager,
    area: Rect,
    buffer: &mut Buffer,
) {
    let muted = theme.style("muted");
    let count = badge(row.unread);
    let style = if row.heading || row.dim {
        muted
    } else {
        Style::new().fg(theme.color("text.primary"))
    };
    let style = if count.is_empty() {
        style
    } else {
        style.bold()
    };
    let cells = usize::from(area.width);
    let before = usize::from(row.indent) * 2 + 2;
    let after = width(&count) + width(&row.right) + 2;
    let text = fit(&row.text, cells.saturating_sub(before + after));
    let gap = cells.saturating_sub(
        before + width(&text) + after - 2 + usize::from(!count.is_empty() && !row.right.is_empty()),
    );
    let mut spans = vec![
        Span::raw(if chosen { "> " } else { "  " }),
        Span::raw("  ".repeat(usize::from(row.indent))),
        Span::styled(text, style),
        Span::raw(" ".repeat(gap)),
        Span::styled(count.clone(), theme.style("keyword")),
    ];
    if !row.right.is_empty() {
        if !count.is_empty() {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(row.right.clone(), muted));
    }
    let top = Rect {
        height: area.height.min(1),
        ..area
    };
    Line::from(spans).render(top, buffer);
    if let (Some(detail), 2) = (&row.detail, area.height) {
        let line = fit(detail, cells.saturating_sub(before));
        let line = format!("{}{line}", " ".repeat(before));
        Line::styled(line, muted).render(
            Rect {
                y: area.y + 1,
                height: 1,
                ..area
            },
            buffer,
        );
    }
    if chosen {
        let style = theme.style(if focused {
            "active_selected"
        } else {
            "selected"
        });
        buffer.set_style(area, Style { fg: None, ..style });
    }
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;
