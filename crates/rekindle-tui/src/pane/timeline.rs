//! The message list every conversation pane uses: which message the cursor is
//! on, which part of the history is on screen, and how a message is drawn.
//!
//! The view is held by a message, never by a row count, so what arrives above
//! or below it does not move what the reader is looking at.

mod draw;
mod inside;
mod rows;

use std::collections::HashSet;
use std::ops::RangeInclusive;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::Widget;
use rekindle_client::fmt::format_time_short;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::subscription_events::ConversationRef;

use self::draw::{threads_by_message, Draw};
use self::inside::Inside;
pub use self::inside::{NotInside, Step};
use self::rows::Kept;
#[cfg(test)]
use self::rows::{Columns, TEXT_KEEPS};
use super::list::{wrap, Move};
use crate::a11y::{Node, Role};
use crate::scroll::Extent;
use crate::store::conversation::{Conversation, Loaded};
use crate::store::message::{Body, Message};
use crate::store::Store;
use crate::tokens::{State, Theme, Token};

/// What holds the view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Held {
    /// The newest message stays at the bottom.
    #[default]
    Newest,
    /// This message is the first on screen.
    Top(HistoryPlace),
    /// This message is the last on screen.
    Bottom(HistoryPlace),
}

/// One pane's place in a conversation.
#[derive(Debug, Clone, Default)]
pub struct Timeline {
    held: Held,
    /// The message the cursor is on; the newest when none.
    cursor: Option<HistoryPlace>,
    /// Where the selection began, in Select mode.
    anchor: Option<HistoryPlace>,
    /// Hidden messages the user asked to see.
    revealed: HashSet<HistoryPlace>,
    query: Option<String>,
    /// What the last frame showed whole, by screen row: for the mouse, for
    /// moving by pages and for what counts as read.
    shown: Vec<(HistoryPlace, u16, u16)>,
    /// Where it was last drawn.
    area: Rect,
    /// What the messages on screen say, laid out.
    kept: Kept,
    /// The runs of cells the last frame drew as links, and where each goes.
    links: Vec<(Rect, String)>,
    /// A selection inside one message, while one is open.
    inside: Option<Inside>,
}

impl Timeline {
    /// The message the cursor is on.
    #[must_use]
    pub fn selected<'a>(&self, conversation: &'a Conversation) -> Option<&'a Message> {
        self.cursor
            .as_ref()
            .and_then(|place| conversation.row(place))
            .or_else(|| conversation.rows().next_back())
    }

    /// The messages selected, oldest first: the one under the cursor when
    /// there is no selection.
    #[must_use]
    pub fn selection<'a>(&self, conversation: &'a Conversation) -> Vec<&'a Message> {
        let Some(range) = self.range(conversation) else {
            return Vec::new();
        };
        conversation
            .rows()
            .filter(|row| range.contains(&row.place) && row.is_message())
            .collect()
    }

    fn range(&self, conversation: &Conversation) -> Option<RangeInclusive<HistoryPlace>> {
        let cursor = self.selected(conversation)?.place.clone();
        let anchor = self.anchor.clone().unwrap_or_else(|| cursor.clone());
        Some(if anchor <= cursor {
            anchor..=cursor
        } else {
            cursor..=anchor
        })
    }

    /// Begin or end selecting several messages.
    pub fn select(&mut self, on: bool, conversation: &Conversation) {
        self.inside = None;
        self.anchor = on
            .then(|| self.selected(conversation).map(|row| row.place.clone()))
            .flatten();
    }

    /// Move the cursor. Returns whether it stood at the oldest message held,
    /// so that an older page has to be asked for.
    pub fn go(&mut self, to: Move, conversation: &Conversation) -> bool {
        self.inside = None;
        let rows: Vec<&HistoryPlace> = conversation.rows().map(|row| &row.place).collect();
        let Some(last) = rows.len().checked_sub(1) else {
            return false;
        };
        let at = self
            .selected(conversation)
            .and_then(|row| rows.binary_search(&&row.place).ok())
            .unwrap_or(last);
        let next = if to == Move::FirstUnread {
            conversation
                .first_unread()
                .and_then(|place| rows.binary_search(&place).ok())
                .unwrap_or(last)
        } else {
            to.from(at, last, self.shown.len())
        };
        if next == last {
            self.cursor = None;
            self.held = Held::Newest;
        } else {
            self.cursor = Some(rows[next].clone());
            if to == Move::FirstUnread {
                self.held = Held::Top(rows[next].clone());
            }
        }
        next == 0
    }

    /// Put the cursor on the message at `place`.
    pub fn go_to(&mut self, place: &HistoryPlace) {
        self.cursor = Some(place.clone());
    }

    /// Select a published message without depending on its rendered row.
    pub fn focus_named(&mut self, key: &str) -> bool {
        let Some((place, ..)) = self
            .shown
            .iter()
            .find(|(place, ..)| message_key(place) == key)
        else {
            return false;
        };
        self.cursor = Some(place.clone());
        self.anchor = None;
        self.inside = None;
        true
    }

    /// Put the cursor on the message drawn in screen row `y`.
    pub fn click(&mut self, y: u16) -> bool {
        let hit = self
            .shown
            .iter()
            .find(|(_, top, height)| (*top..top + height).contains(&y));
        if let Some((place, ..)) = hit {
            self.cursor = Some(place.clone());
            self.anchor = None;
        }
        hit.is_some()
    }

    /// The messages the last frame showed to their end, as nodes, oldest
    /// first: who wrote each and when as its name, its text as its value.
    /// `focused` says whether the pane has the keys.
    #[must_use]
    pub fn nodes(&self, of: &ConversationRef, store: &Store, focused: bool) -> Vec<Node> {
        let Some(conversation) = store.conversation(of) else {
            return Vec::new();
        };
        let cursor = self.selected(conversation).map(|row| &row.place);
        self.shown
            .iter()
            .filter_map(|(place, top, height)| {
                let row = conversation.row(place).filter(|row| row.is_message())?;
                let who = store.author(of, &row.author);
                let when = format_time_short(row.at.cast_unsigned());
                let key = message_key(place);
                let mut node = Node::new(key, Role::Message, format!("{}, {when}", who.as_str()));
                node.value = self.text(row).map(str::to_owned);
                node.relayed = !row.own;
                node.selected = Some(cursor == Some(place));
                node.focused = focused && cursor == Some(place);
                node.bounds = Rect::new(self.area.x, *top, self.area.width, *height);
                node.actions = vec!["reply", "copy", "item-menu"];
                Some(node)
            })
            .collect()
    }

    /// Where the last frame was in `conversation`, counted in messages.
    #[must_use]
    pub fn extent(&self, conversation: &Conversation) -> Extent {
        let first = self.shown.first().map(|(place, ..)| place);
        let offset = first.map_or(0, |first| {
            conversation.rows().filter(|row| row.place < *first).count()
        });
        Extent {
            content: conversation.rows().count(),
            viewport: self.shown.len(),
            offset,
        }
    }

    /// The last message the last frame showed to its end.
    #[must_use]
    pub fn last_shown(&self) -> Option<&HistoryPlace> {
        self.shown.last().map(|(place, ..)| place)
    }

    /// The screen row the message under the cursor begins in.
    #[must_use]
    pub fn cursor_row(&self, conversation: &Conversation) -> Option<u16> {
        let selected = &self.selected(conversation)?.place;
        let mut shown = self.shown.iter();
        shown.find_map(|(place, top, _)| (place == selected).then_some(*top))
    }

    /// Show the hidden message under the cursor.
    pub fn reveal(&mut self, conversation: &Conversation) {
        if let Some(row) = self.selected(conversation) {
            self.revealed.insert(row.place.clone());
        }
    }

    /// The text of `row` as this pane may show it: a hidden one only when it
    /// was revealed.
    #[must_use]
    pub fn text<'a>(&self, row: &'a Message) -> Option<&'a str> {
        match &row.body {
            Body::Hidden(text) if self.revealed.contains(&row.place) => Some(text.as_str()),
            _ => row.text().map(crate::text::Safe::as_str),
        }
    }

    pub fn search(&mut self, query: Option<String>) {
        self.query = query.filter(|query| !query.is_empty());
    }

    #[must_use]
    pub const fn is_searching(&self) -> bool {
        self.query.is_some()
    }

    /// Go to the next message that holds what was searched for, going round
    /// at the end. Returns whether there is one.
    pub fn next_match(&mut self, forward: bool, conversation: &Conversation) -> bool {
        let Some(query) = self.query.as_ref().map(|query| query.to_lowercase()) else {
            return false;
        };
        let found: Vec<&HistoryPlace> = conversation
            .rows()
            .filter(|row| {
                self.text(row)
                    .is_some_and(|text| text.to_lowercase().contains(&query))
            })
            .map(|row| &row.place)
            .collect();
        let Some(cursor) = self.selected(conversation).map(|row| &row.place) else {
            return false;
        };
        let next = if forward {
            found
                .iter()
                .find(|place| **place > cursor)
                .or(found.first())
        } else {
            found
                .iter()
                .rev()
                .find(|place| **place < cursor)
                .or(found.last())
        };
        if let Some(place) = next {
            self.cursor = Some((*place).clone());
        }
        next.is_some()
    }

    /// The messages the last frame showed to their end. When the newest is
    /// among them, everything held is: the reader is at the bottom.
    pub fn seen<'a>(&self, conversation: &'a Conversation) -> Vec<&'a Message> {
        let newest = conversation.rows().next_back().map(|row| &row.place);
        let at_bottom = self.shown.last().map(|(place, ..)| place) == newest;
        conversation
            .rows()
            .filter(|row| at_bottom || self.shown.iter().any(|(place, ..)| *place == row.place))
            .filter(|row| row.is_message() && !row.own)
            .collect()
    }

    /// The runs of cells the last frame drew as links, each with where it
    /// goes. A link that wraps is a run a row.
    #[must_use]
    pub fn links(&self) -> &[(Rect, String)] {
        &self.links
    }

    /// Draw `of` in `area`, the newest at the bottom.
    pub fn draw(
        &mut self,
        of: &ConversationRef,
        focused: bool,
        store: &Store,
        theme: &Theme,
        area: Rect,
        buffer: &mut Buffer,
    ) {
        self.shown.clear();
        self.links.clear();
        self.area = area;
        let Some(conversation) = store.conversation(of) else {
            return;
        };
        if conversation.is_empty() {
            say(&empty_text(conversation.loaded()), theme, area, buffer);
            return;
        }
        let selected = self.range(conversation);
        let draw = Draw {
            of,
            store,
            theme,
            conversation,
            width: usize::from(area.width),
            unread_from: conversation.first_unread(),
            threads: threads_by_message(of, store),
        };
        let rows: Vec<&Message> = conversation.rows().collect();
        self.kept.begin();
        let blocks = self.visible(&rows, &draw, usize::from(area.height));
        self.kept.end();
        let used: usize = blocks.iter().map(|(_, lines)| lines.len()).sum();
        // A short conversation stands on the composer, not under the title.
        let mut y = i64::from(area.bottom()) - i64::try_from(used).unwrap_or(i64::MAX);
        if matches!(self.held, Held::Top(_)) && used >= usize::from(area.height) {
            y = i64::from(area.top());
        }
        for (at, lines) in blocks {
            let place = &rows[at].place;
            // A selection inside the message marks its own cells.
            let marked = selected.as_ref().is_some_and(|range| range.contains(place))
                && self.selected_inside(place).is_none();
            let marks = self.kept.marks(place);
            let top = y;
            for (nth, line) in lines.into_iter().enumerate() {
                if let Ok(row) = u16::try_from(y) {
                    if (area.top()..area.bottom()).contains(&row) {
                        let row = Rect::new(area.x, row, area.width, 1);
                        line.render(row, buffer);
                        for mark in marks.iter().filter(|mark| mark.line == nth) {
                            let cut = |cells: usize| u16::try_from(cells).unwrap_or(u16::MAX);
                            let run = Rect {
                                x: row.x.saturating_add(cut(mark.column)),
                                width: cut(mark.cells),
                                ..row
                            };
                            let run = run.intersection(row);
                            if !run.is_empty() {
                                self.links.push((run, mark.to.clone()));
                            }
                        }
                        // What is selected is a fill where the pane has
                        // the keys, and one step off the ground where not.
                        if marked {
                            let style = if focused {
                                theme.state(State::Selected)
                            } else {
                                theme.fill(Token::Raised)
                            };
                            buffer.set_style(row, style);
                        }
                    }
                }
                y += 1;
            }
            // Only one whose end is on screen was read.
            if y <= i64::from(area.bottom()) {
                let top = u16::try_from(top.max(i64::from(area.top()))).unwrap_or(area.top());
                let height = u16::try_from(y - i64::from(top)).unwrap_or_default();
                self.shown.push((place.clone(), top, height));
            }
        }
    }

    /// The rows on screen and their lines, so that the cursor is among them.
    fn visible(
        &mut self,
        rows: &[&Message],
        draw: &Draw<'_>,
        height: usize,
    ) -> Vec<(usize, Vec<Line<'static>>)> {
        let last = rows.len() - 1;
        let at = |place: &HistoryPlace| {
            rows.binary_search_by(|row| row.place.cmp(place))
                .unwrap_or_else(|next| next.min(last))
        };
        let cursor = self.cursor.as_ref().map_or(last, at);
        let lines = |index: usize| {
            let before = index.checked_sub(1).map(|before| rows[before]);
            self.lines(rows[index], before, draw)
        };
        let down_from = |first: usize| {
            let mut blocks = Vec::new();
            let mut used = 0;
            for index in first..rows.len() {
                if used >= height {
                    break;
                }
                let lines = lines(index);
                used += lines.len();
                blocks.push((index, lines));
            }
            (blocks, used)
        };
        let up_from = |bottom: usize| {
            let mut blocks = Vec::new();
            let mut used = 0;
            for index in (0..=bottom).rev() {
                if used >= height {
                    break;
                }
                let lines = lines(index);
                used += lines.len();
                blocks.push((index, lines));
            }
            blocks.reverse();
            blocks
        };
        let holds_cursor = |blocks: &[(usize, Vec<Line<'static>>)]| {
            blocks.iter().any(|(index, _)| *index == cursor)
        };
        let blocks = match &self.held {
            Held::Newest => up_from(last),
            Held::Bottom(place) => up_from(at(place)),
            Held::Top(place) => {
                let (blocks, used) = down_from(at(place));
                if used < height {
                    up_from(last)
                } else {
                    blocks
                }
            }
        };
        if holds_cursor(&blocks) {
            return blocks;
        }
        // The cursor left the screen: the edge it left by follows it.
        let above = blocks.first().is_some_and(|(first, _)| cursor < *first);
        let place = rows[cursor].place.clone();
        let (blocks, held) = if above {
            (down_from(cursor).0, Held::Top(place))
        } else {
            (up_from(cursor), Held::Bottom(place))
        };
        self.held = held;
        blocks
    }
}

fn message_key(place: &HistoryPlace) -> String {
    format!("{place:?}")
}

fn empty_text(loaded: &Loaded) -> String {
    match loaded {
        Loaded::Nothing | Loaded::Newest | Loaded::Older => crate::words::shell::LOADING.to_owned(),
        Loaded::More | Loaded::All => crate::words::composer::NOTHING_SAID.to_owned(),
        Loaded::Failed(why) => why.as_str().to_owned(),
    }
}

/// A bounded block of prose half way down `area`, beginning where text begins:
/// prose is never centred.
pub fn say(text: &str, theme: &Theme, area: Rect, buffer: &mut Buffer) {
    const MARGIN: u16 = 2;
    let inner = area.width.saturating_sub(MARGIN.saturating_mul(2)).min(72);
    let lines = wrap(text, usize::from(inner));
    let height = u16::try_from(lines.len()).unwrap_or(area.height);
    let top = area.top() + area.height.saturating_sub(height) / 2;
    for (y, range) in (top..area.bottom()).zip(lines) {
        let line = Line::styled(
            text.get(range).unwrap_or_default().to_owned(),
            theme.text(Token::Muted),
        );
        line.render(
            Rect::new(area.x.saturating_add(MARGIN), y, inner, 1),
            buffer,
        );
    }
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
