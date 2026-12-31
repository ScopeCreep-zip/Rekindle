//! The one list: the sidebar, members, threads, activity, pickers and pages
//! are all this. What is chosen is kept by what it is, never by its row, so
//! rows that come and go do not move the choice.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use rekindle_types::attention::{Badge, Rank, Unread};
use rekindle_workspace::session::SessionId;
use rekindle_workspace::target::Target;

use crate::a11y::{Node, Role};
use crate::input::action::Action;
use crate::scroll::Extent;
use crate::text::{cut, Cells, Keep};
use crate::tokens::{Glyph, Glyphs, State, Theme, Token};

pub(crate) use crate::text::columns as width;

/// Where the rows of `text` begin and end in `cells`, broken between words.
pub(crate) fn wrap(text: &str, cells: usize) -> Vec<std::ops::Range<usize>> {
    let cells = Cells(u16::try_from(cells).unwrap_or(u16::MAX));
    crate::text::wrap(text, cells, crate::text::Wrap::Prose)
}

/// `text` cut to `cells`, marked where it was cut.
pub(crate) fn fit(text: &str, cells: usize, theme: &Theme) -> String {
    let cells = Cells(u16::try_from(cells).unwrap_or(u16::MAX));
    cut(text, cells, Keep::Start, theme.glyph(Glyph::Cut)).into_owned()
}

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

impl Item {
    /// The identity shared by list selection and its semantic node.
    pub fn key(&self) -> String {
        match self {
            Self::Run(action) => format!("action:{}", action.name()),
            _ => format!("{self:?}"),
        }
    }
}

/// One line of a list, or two when it has a detail.
#[derive(Debug, Clone, Default)]
pub struct Row {
    /// What choosing it chooses; none for a line that only says something.
    pub item: Option<Item>,
    pub indent: u16,
    /// A mark before the text, drawn as this terminal shows it.
    pub mark: Option<Glyph>,
    pub text: String,
    /// At the right end, after the unread badge.
    pub right: String,
    pub unread: Unread,
    pub detail: Option<String>,
    pub heading: bool,
    /// It is not here now: offline, closed or refused.
    pub dim: bool,
    /// Its value is a thing to attend to. The value says so in words too.
    pub alert: bool,
    /// Another name it is found by, which is not drawn.
    pub alias: Option<String>,
    /// A fixed-cell image whose rows must remain together and unmodified.
    pub raster: bool,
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

    pub(crate) fn height(&self, cells: u16) -> u16 {
        if self.raster {
            return u16::try_from(self.text.lines().count()).unwrap_or(u16::MAX);
        }
        // The marks rows have take as many cells in either form.
        let mark = self
            .mark
            .map_or(0, |mark| width(Glyphs::UNICODE.of(mark)) + 1);
        let before = usize::from(self.indent) * 2 + 2 + mark;
        let lines = self.detail.as_ref().map_or(0, |detail| {
            wrap(detail, usize::from(cells).saturating_sub(before).max(1))
                .len()
                .max(1)
        });
        1_u16.saturating_add(u16::try_from(lines).unwrap_or(u16::MAX))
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
#[derive(Debug, Clone)]
enum Selection {
    Item(Item),
    Reading(usize),
}

#[derive(Debug, Clone, Default)]
pub struct List {
    selected: Option<Selection>,
    /// The first row on screen.
    first: usize,
    shown: Vec<(u16, u16, Item)>,
    drawn: Vec<(usize, Rect)>,
    /// Where it was last drawn.
    area: Rect,
}

impl List {
    /// Focus an existing item without activating it or consulting screen cells.
    pub fn focus_named(&mut self, key: &str, rows: &[Row]) -> bool {
        let Some((index, row)) = rows.iter().enumerate().find(|(index, row)| {
            row.item.as_ref().map_or_else(
                || !row.heading && key == format!("note:{index}"),
                |item| item.key() == key,
            )
        }) else {
            return false;
        };
        self.selected = Some(
            row.item
                .clone()
                .map_or(Selection::Reading(index), Selection::Item),
        );
        true
    }
    /// The row chosen: the first there is until one was, and again when that
    /// one is gone.
    fn at(&self, rows: &[Row]) -> Option<usize> {
        let held = self.selected.as_ref().and_then(|held| match held {
            Selection::Item(item) => rows.iter().position(|row| row.item.as_ref() == Some(item)),
            Selection::Reading(index) => rows
                .get(*index)
                .filter(|row| row.item.is_none() && !row.heading)
                .map(|_| *index),
        });
        held.or_else(|| rows.iter().position(|row| row.item.is_some()))
    }

    #[must_use]
    pub fn selected<'a>(&self, rows: &'a [Row]) -> Option<&'a Item> {
        rows.get(self.at(rows)?)?.item.as_ref()
    }

    /// The row the cursor is on, also one that can only be read.
    #[must_use]
    pub fn selected_row<'a>(&self, rows: &'a [Row]) -> Option<&'a Row> {
        rows.get(self.at(rows)?)
    }

    /// Where it was last drawn.
    #[must_use]
    pub const fn area(&self) -> Rect {
        self.area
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
        self.selected = Some(Selection::Item(choices[to].clone()));
    }

    /// Go through every row but the headings, also those that can only be
    /// read. Returns whether the cursor moved.
    pub fn browse(&mut self, to: Move, rows: &[Row]) -> bool {
        let choices: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| (!row.heading).then_some(index))
            .collect();
        let Some(last) = choices.len().checked_sub(1) else {
            return false;
        };
        let held = self
            .at(rows)
            .and_then(|held| choices.iter().position(|index| *index == held));
        // Where nothing is chosen yet, a move begins and does not go past.
        let to = match held {
            Some(at) => to.from(at, last, self.drawn.len()),
            None if to == Move::Last => last,
            None => 0,
        };
        let index = choices[to];
        self.selected = Some(
            rows[index]
                .item
                .clone()
                .map_or(Selection::Reading(index), Selection::Item),
        );
        held != Some(to)
    }

    /// Choose what is drawn in screen row `y`.
    pub fn click(&mut self, y: u16) -> Option<Item> {
        let (index, _) = self
            .drawn
            .iter()
            .find(|(_, bounds)| (bounds.top()..bounds.bottom()).contains(&y))?;
        self.selected = Some(Selection::Reading(*index));
        let (.., item) = self
            .shown
            .iter()
            .find(|(top, height, _)| (*top..top + height).contains(&y))?;
        let item = item.clone();
        self.selected = Some(Selection::Item(item.clone()));
        Some(item)
    }

    /// The screen row of what is chosen: the first one until something was.
    #[must_use]
    pub fn cursor_row(&self) -> Option<u16> {
        let chosen = |(.., item): &&(u16, u16, Item)| {
            self.selected
                .as_ref()
                .is_none_or(|held| matches!(held, Selection::Item(selected) if selected == item))
        };
        self.shown.iter().find(chosen).map(|(top, ..)| *top)
    }

    pub fn draw(
        &mut self,
        rows: &[Row],
        focused: bool,
        theme: &Theme,
        area: Rect,
        buffer: &mut Buffer,
    ) {
        let area = area.intersection(*buffer.area());
        self.shown.clear();
        self.drawn.clear();
        self.area = area;
        let chosen = self.at(rows);
        self.first = self.first_row(rows, chosen, area.height);
        let mut y = area.top();
        for (at, row) in rows.iter().enumerate().skip(self.first) {
            if y >= area.bottom() {
                break;
            }
            let height = row.height(area.width).min(area.bottom() - y);
            let place = Rect { y, height, ..area };
            self.drawn.push((at, place));
            draw_row(row, chosen == Some(at), focused, theme, place, buffer);
            if let Some(item) = &row.item {
                self.shown.push((y, height, item.clone()));
            }
            y += height;
        }
    }

    /// Where the last frame was in `rows`, counted in rows.
    #[must_use]
    pub fn extent(&self, rows: &[Row]) -> Extent {
        Extent {
            content: rows.len(),
            viewport: usize::from(self.area.height),
            offset: self.first,
        }
    }

    /// Every row as a node, in order. One that is not on screen has no
    /// bounds. `focused` says whether the list has the keys.
    #[must_use]
    pub fn nodes(&self, rows: &[Row], focused: bool) -> Vec<Node> {
        let chosen = self.at(rows);
        rows.iter()
            .enumerate()
            .map(|(at, row)| {
                let (key, role) = match &row.item {
                    Some(item) => (item.key(), Role::Item),
                    None => (
                        format!("note:{at}"),
                        if row.heading {
                            Role::Heading
                        } else {
                            Role::Item
                        },
                    ),
                };
                let mut node = Node::new(
                    key,
                    role,
                    if row.raster {
                        crate::words::overlay::QR_CODE
                    } else {
                        row.text.as_str()
                    },
                );
                node.value = match (row.right.is_empty(), row.detail.as_deref()) {
                    (true, detail) => detail.map(str::to_owned),
                    (false, None) => Some(row.right.clone()),
                    (false, Some(detail)) => Some(format!("{} — {detail}", row.right)),
                };
                if let Some(alias) = &row.alias {
                    node.value = Some(match node.value.take() {
                        Some(value) => format!("{value} — {alias}"),
                        None => alias.clone(),
                    });
                }
                if !row.heading {
                    node.selected = Some(chosen == Some(at));
                    node.focused = focused && chosen == Some(at);
                }
                node.bounds = self
                    .drawn
                    .iter()
                    .find(|(index, _)| *index == at)
                    .map_or(Rect::default(), |(_, bounds)| *bounds);
                node.unread = badge(row.unread)
                    .trim_start_matches('@')
                    .parse()
                    .unwrap_or(0);
                if let Some(item) = &row.item {
                    node.selected = Some(chosen == Some(at));
                    node.focused = focused && chosen == Some(at);
                    node.actions = vec!["open"];
                    let drawn = self.shown.iter().find(|(.., shown)| shown == item);
                    if let Some((y, height, _)) = drawn {
                        node.bounds = Rect::new(self.area.x, *y, self.area.width, *height);
                    }
                }
                node
            })
            .collect()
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
            let Some(rest) = left.checked_sub(rows[at].height(self.area.width)) else {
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
    theme: &Theme,
    area: Rect,
    buffer: &mut Buffer,
) {
    if row.raster {
        let needed_width = row.text.lines().map(width).max().unwrap_or(0);
        let needed_height = row.text.lines().count();
        if needed_width > usize::from(area.width) || needed_height > usize::from(area.height) {
            let message = crate::words::asking::needs_room(needed_width, needed_height);
            crate::overlay::prose(&message, theme.text(Token::Body), area, buffer);
        } else {
            for (offset, line) in row.text.lines().enumerate() {
                let y = area.y + u16::try_from(offset).unwrap_or_default();
                Line::styled(line, theme.qr()).render(Rect::new(area.x, y, area.width, 1), buffer);
            }
        }
        return;
    }
    let muted = theme.text(Token::Muted);
    let count = badge(row.unread);
    // A fact is its value: the name of it stands back, and the value is what
    // is read. Beside a control it is the other way round.
    let fact = row.item.is_none() && !row.heading && !row.right.is_empty();
    // A section's name is quiet lettering; what is not here now recedes.
    let style = if row.heading {
        theme.text(Token::Faint)
    } else if row.dim || fact {
        muted
    } else {
        theme.text(Token::Body)
    };
    // Something unread is told by weight as well as by its count.
    let style = if count.is_empty() {
        style
    } else {
        style.patch(theme.weight(Modifier::BOLD))
    };
    let cells = usize::from(area.width);
    let mark = row
        .mark
        .map_or_else(String::new, |mark| format!("{} ", theme.glyph(mark)));
    let before = usize::from(row.indent) * 2 + 2 + width(&mark);
    // A long value leaves its name room to be read.
    let right = fit(&row.right, cells.saturating_sub(before) * 2 / 3, theme);
    let after = width(&count) + width(&right) + 2;
    let text = fit(&row.text, cells.saturating_sub(before + after), theme);
    let gap = cells.saturating_sub(
        before + width(&text) + after - 2 + usize::from(!count.is_empty() && !right.is_empty()),
    );
    // A retained selection is not a second input cursor in another panel.
    let lead = if chosen && focused {
        Span::styled(
            format!("{} ", theme.glyph(Glyph::Bar)),
            theme.text(Token::Accent),
        )
    } else {
        Span::raw("  ")
    };
    let mut spans = vec![
        lead,
        Span::raw("  ".repeat(usize::from(row.indent))),
        Span::styled(mark, style),
        Span::styled(text, style),
        Span::raw(" ".repeat(gap)),
        Span::styled(count.clone(), theme.text(Token::Attention)),
    ];
    if !right.is_empty() {
        if !count.is_empty() {
            spans.push(Span::raw(" "));
        }
        let value = match (row.alert, fact) {
            (true, _) => theme.text(Token::Warning),
            (false, true) => theme.text(Token::Body),
            (false, false) => muted,
        };
        spans.push(Span::styled(right, value));
    }
    let top = Rect {
        height: area.height.min(1),
        ..area
    };
    Line::from(spans).render(top, buffer);
    if let Some(detail) = &row.detail {
        for (index, range) in wrap(detail, cells.saturating_sub(before).max(1))
            .into_iter()
            .take(usize::from(area.height.saturating_sub(1)))
            .enumerate()
        {
            let text = detail.get(range).unwrap_or_default().trim_end();
            let line = format!("{}{text}", " ".repeat(before));
            Line::styled(line, muted).render(
                Rect {
                    y: area.y + 1 + u16::try_from(index).unwrap_or_default(),
                    height: 1,
                    ..area
                },
                buffer,
            );
        }
    }
    // Only the list that owns input paints the selected-row treatment.
    if chosen && focused {
        buffer.set_style(area, theme.state(State::Selected));
    }
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;
