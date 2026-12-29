//! The message list every conversation pane uses: which message the cursor is
//! on, which part of the history is on screen, and how a message is drawn.
//!
//! The view is held by a message, never by a row count, so what arrives above
//! or below it does not move what the reader is looking at.

mod draw;

use std::collections::HashSet;
use std::ops::RangeInclusive;

use chrono::{Local, TimeZone};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use rekindle_client::fmt::{format_time_short, AUTOMOD_BLURRED, EDITED};
use rekindle_types::disappearing::notice_text;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::subscription_events::ConversationRef;

use self::draw::{threads_by_message, Draw};
use super::list::Move;
use crate::store::conversation::{Conversation, Loaded};
use crate::store::message::{Body, Message};
use crate::store::Store;
use crate::text::{fit, wrap};
use crate::theme::ThemeManager;

/// Messages of one author this close together share a header.
const TOGETHER_MS: i64 = 7 * 60 * 1000;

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
        self.anchor = on
            .then(|| self.selected(conversation).map(|row| row.place.clone()))
            .flatten();
    }

    /// Move the cursor. Returns whether it stood at the oldest message held,
    /// so that an older page has to be asked for.
    pub fn go(&mut self, to: Move, conversation: &Conversation) -> bool {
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

    /// Draw `of` in `area`, the newest at the bottom.
    pub fn draw(
        &mut self,
        of: &ConversationRef,
        focused: bool,
        store: &Store,
        theme: &ThemeManager,
        area: Rect,
        buffer: &mut Buffer,
    ) {
        self.shown.clear();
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
        let blocks = self.visible(&rows, &draw, usize::from(area.height));
        let used: usize = blocks.iter().map(|(_, lines)| lines.len()).sum();
        // A short conversation stands on the composer, not under the title.
        let mut y = i64::from(area.bottom()) - i64::try_from(used).unwrap_or(i64::MAX);
        if matches!(self.held, Held::Top(_)) && used >= usize::from(area.height) {
            y = i64::from(area.top());
        }
        for (at, lines) in blocks {
            let place = &rows[at].place;
            let marked = selected.as_ref().is_some_and(|range| range.contains(place));
            let top = y;
            for line in lines {
                if let Ok(row) = u16::try_from(y) {
                    if (area.top()..area.bottom()).contains(&row) {
                        let row = Rect::new(area.x, row, area.width, 1);
                        line.render(row, buffer);
                        if marked {
                            let style = theme.style(if focused {
                                "active_selected"
                            } else {
                                "selected"
                            });
                            buffer.set_style(row, Style { fg: None, ..style });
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

    fn lines(
        &self,
        row: &Message,
        before: Option<&Message>,
        draw: &Draw<'_>,
    ) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        let muted = draw.theme.style("muted");
        let day = day_of(row.at);
        if before.is_none_or(|before| day_of(before.at) != day) {
            lines.push(draw.rule(&day, muted));
        }
        if draw.unread_from == Some(&row.place) {
            lines.push(draw.rule("new", draw.theme.style("keyword")));
        }
        match &row.body {
            Body::Gap => {
                let who = draw.store.author(draw.of, &row.author);
                let text = format!("Some messages by {} may be missing here", who.as_str());
                lines.push(draw.rule(&text, muted));
                return lines;
            }
            Body::Timer(seconds) => {
                let who = draw.store.author(draw.of, &row.author);
                lines.push(draw.rule(&notice_text(who.as_str(), *seconds), muted));
                return lines;
            }
            _ => {}
        }
        let continues = lines.is_empty()
            && before.is_some_and(|before| {
                before.is_message()
                    && before.author == row.author
                    && row.at - before.at < TOGETHER_MS
                    && row.reply_to.is_none()
                    && row.repeats.is_none()
            });
        if !continues {
            lines.push(self.header(row, draw));
        }
        if let Some(parent) = &row.reply_to {
            lines.push(draw.quote(parent));
        }
        if let Some(from) = &row.forwarded_from {
            lines.push(draw.note(&format!("forwarded from {}", from.as_str()), muted));
        }
        if let Some(reply) = &row.repeats {
            let name = draw
                .of
                .community()
                .and_then(|community| draw.store.thread(community, &reply.thread_id))
                .map_or("a thread", |thread| thread.name.as_str());
            let name = crate::text::Safe::line(name);
            lines.push(draw.note(&format!("replied in {}", name.as_str()), muted));
        }
        self.body(row, draw, &mut lines);
        draw.attached(row, &mut lines);
        draw.delivery(row, &mut lines);
        lines
    }

    fn header(&self, row: &Message, draw: &Draw<'_>) -> Line<'static> {
        let muted = draw.theme.style("muted");
        let name = draw.store.author(draw.of, &row.author);
        let name_style = if row.own {
            draw.theme.style("keyword")
        } else {
            Style::new().fg(draw.theme.color("text.primary")).bold()
        };
        let mut spans = vec![
            Span::styled(format_time_short(row.at.cast_unsigned()), muted),
            Span::raw(" "),
            Span::styled(
                fit(name.as_str(), draw.width.saturating_sub(16)),
                name_style,
            ),
        ];
        if row.pinned {
            spans.push(Span::styled("  pinned", muted));
        }
        Line::from(spans)
    }

    fn body(&self, row: &Message, draw: &Draw<'_>, lines: &mut Vec<Line<'static>>) {
        let muted = draw.theme.style("muted");
        let said = match &row.body {
            Body::RemovedBy(moderator) => {
                let who = draw.store.author(draw.of, moderator);
                rekindle_client::fmt::removed_by(who.as_str())
            }
            Body::Hidden(_) if !self.revealed.contains(&row.place) => AUTOMOD_BLURRED.to_owned(),
            Body::AwaitsKey => "Waiting for the key".to_owned(),
            Body::Withheld(why) => why.as_str().to_owned(),
            _ => {
                let text = self.text(row).unwrap_or_default();
                if text.is_empty() {
                    return;
                }
                let style = Style::new().fg(draw.theme.color("text.primary"));
                for range in wrap(text, draw.width.saturating_sub(2)) {
                    let line = text.get(range).unwrap_or_default();
                    lines.push(self.highlighted(line, style, draw));
                }
                if row.edited {
                    if let Some(line) = lines.last_mut() {
                        line.push_span(Span::styled(format!(" {EDITED}"), muted));
                    }
                }
                return;
            }
        };
        for range in wrap(&said, draw.width.saturating_sub(2)) {
            let line = said.get(range).unwrap_or_default();
            lines.push(draw.note(line, muted));
        }
    }

    /// `line` with what was searched for marked.
    fn highlighted(&self, line: &str, style: Style, draw: &Draw<'_>) -> Line<'static> {
        let mut spans = vec![Span::raw("  ")];
        let Some(query) = &self.query else {
            spans.push(Span::styled(line.to_owned(), style));
            return Line::from(spans);
        };
        let mark = draw.theme.style("warning_style").reversed();
        let mut rest = line;
        while let Some(at) = find_ignoring_case(rest, query) {
            let (before, found) = rest.split_at(at.start);
            let (found, after) = found.split_at(at.end - at.start);
            spans.push(Span::styled(before.to_owned(), style));
            spans.push(Span::styled(found.to_owned(), mark));
            rest = after;
        }
        spans.push(Span::styled(rest.to_owned(), style));
        Line::from(spans)
    }
}

/// Where `query` first stands in `text`, whatever the case of either.
fn find_ignoring_case(text: &str, query: &str) -> Option<std::ops::Range<usize>> {
    let wanted = query.to_lowercase();
    text.char_indices().find_map(|(start, _)| {
        let mut folded = String::new();
        for (at, character) in text.get(start..)?.char_indices() {
            folded.extend(character.to_lowercase());
            if folded == wanted {
                return Some(start..start + at + character.len_utf8());
            }
            if !wanted.starts_with(&folded) {
                return None;
            }
        }
        None
    })
}

fn empty_text(loaded: &Loaded) -> String {
    match loaded {
        Loaded::Nothing | Loaded::Newest | Loaded::Older => "Loading".to_owned(),
        Loaded::More | Loaded::All => "Nothing has been said here yet.".to_owned(),
        Loaded::Failed(why) => why.as_str().to_owned(),
    }
}

/// One plain sentence in the middle of `area`.
pub fn say(text: &str, theme: &ThemeManager, area: Rect, buffer: &mut Buffer) {
    let lines = wrap(text, usize::from(area.width.saturating_sub(2)));
    let height = u16::try_from(lines.len()).unwrap_or(area.height);
    let top = area.top() + area.height.saturating_sub(height) / 2;
    for (y, range) in (top..area.bottom()).zip(lines) {
        let line = Line::styled(
            text.get(range).unwrap_or_default().to_owned(),
            theme.style("muted"),
        );
        line.centered()
            .render(Rect::new(area.x, y, area.width, 1), buffer);
    }
}

/// The day where the user is.
fn day_of(ms: i64) -> String {
    let time = Local.timestamp_millis_opt(ms).single();
    time.map_or_else(String::new, |time| time.format("%A %-d %B %Y").to_string())
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
