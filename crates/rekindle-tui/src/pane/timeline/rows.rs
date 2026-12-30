//! A message as the lines it takes: its day, its header, what it answers,
//! what it says. What a message says is laid out once for a width and kept
//! while the message stays on screen.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use chrono::{Local, TimeZone};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use rekindle_client::fmt::{format_time_short, AUTOMOD_BLURRED, EDITED};
use rekindle_types::disappearing::notice_text;
use rekindle_types::history_place::HistoryPlace;

use super::draw::Draw;
use super::inside::parts;
use super::Timeline;
use crate::content::Rendered;
use crate::pane::list::{fit, width, wrap};
use crate::store::message::{Body, Message};
use crate::text::Cells;
use crate::tokens::{Glyphs, State, Token};
use crate::words::message as words;

/// Messages of one author this close together share a header.
const TOGETHER_MS: i64 = 7 * 60 * 1000;

/// The widest a line of a message is, in cells. A wider pane adds margin.
const MEASURE: usize = 88;

/// The fewest cells a message's text keeps before a column gives way.
pub(super) const TEXT_KEEPS: usize = 30;

/// Which columns of a message's header fit a pane. They give way in a fixed
/// order as it narrows: notes, then the time; the name is cut last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Columns {
    pub(super) notes: bool,
    pub(super) time: bool,
    /// The cells the name may take.
    pub(super) name: usize,
}

impl Columns {
    /// For a pane `pane` cells wide, a time `time` cells and a name `name`
    /// cells wide.
    pub(super) fn of(pane: usize, time: usize, name: usize) -> Self {
        const NOTES: usize = 8;
        let with_time = time + 1 + name;
        if pane >= TEXT_KEEPS + NOTES && pane >= with_time + NOTES {
            Self {
                notes: true,
                time: true,
                name,
            }
        } else if pane >= TEXT_KEEPS && pane >= with_time {
            Self {
                notes: false,
                time: true,
                name,
            }
        } else {
            Self {
                notes: false,
                time: false,
                name: name.min(pane),
            }
        }
    }
}

/// What one message says, laid out.
struct Laid {
    cells: u16,
    /// The text that was laid out: an edit changes it.
    text: String,
    /// The frame that last asked for it.
    frame: u64,
    /// The grammars of code were there to lay it out with.
    grammars: bool,
    rendered: Rc<Rendered>,
}

/// The layouts of the messages on screen. One that a frame does not ask
/// for is forgotten after that frame, so the cost follows the window.
#[derive(Default)]
pub(super) struct Kept {
    frame: Cell<u64>,
    laid: RefCell<HashMap<HistoryPlace, Laid>>,
    /// The links of each message laid out this frame.
    marks: RefCell<HashMap<HistoryPlace, Vec<Mark>>>,
}

/// Cells of one line of a message that are a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mark {
    /// The line of the message, from its first.
    pub(super) line: usize,
    /// The first cell, from the pane's left edge, and how many.
    pub(super) column: usize,
    pub(super) cells: usize,
    pub(super) to: String,
}

/// A copy of a timeline lays its messages out for itself.
impl Clone for Kept {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// Holds what people wrote: none of it is printed.
impl fmt::Debug for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Kept")
            .field("messages", &self.laid.borrow().len())
            .finish_non_exhaustive()
    }
}

impl Kept {
    /// Begin a frame.
    pub(super) fn begin(&self) {
        self.frame.set(self.frame.get().wrapping_add(1));
        self.marks.borrow_mut().clear();
    }

    /// The links of the message at `place`, as this frame laid it out.
    pub(super) fn marks(&self, place: &HistoryPlace) -> Vec<Mark> {
        self.marks.borrow().get(place).cloned().unwrap_or_default()
    }

    /// End a frame: forget every layout it did not ask for.
    pub(super) fn end(&self) {
        let frame = self.frame.get();
        self.laid.borrow_mut().retain(|_, laid| laid.frame == frame);
    }

    /// `text`, the message at `place`, laid out in `cells`.
    fn layout(
        &self,
        place: &HistoryPlace,
        text: &str,
        cells: Cells,
        glyphs: Glyphs,
    ) -> Rc<Rendered> {
        let frame = self.frame.get();
        // Code laid out before its grammars arrived is laid out again.
        let grammars = crate::content::code::ready();
        let mut laid = self.laid.borrow_mut();
        if let Some(held) = laid.get_mut(place) {
            if held.cells == cells.0 && held.grammars == grammars && held.text == text {
                held.frame = frame;
                return Rc::clone(&held.rendered);
            }
        }
        let rendered = Rc::new(crate::content::render(text, cells, glyphs));
        laid.insert(
            place.clone(),
            Laid {
                cells: cells.0,
                text: text.to_owned(),
                frame,
                grammars,
                rendered: Rc::clone(&rendered),
            },
        );
        rendered
    }
}

impl Timeline {
    pub(super) fn lines(
        &self,
        row: &Message,
        before: Option<&Message>,
        draw: &Draw<'_>,
    ) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        let muted = draw.theme.text(Token::Muted);
        let day = day_of(row.at);
        if before.is_none_or(|before| day_of(before.at) != day) {
            lines.push(draw.rule(&day, draw.theme.text(Token::Faint)));
        }
        // What wants the reader is in the attention tone, never the accent.
        if draw.unread_from == Some(&row.place) {
            lines.push(draw.rule(words::NEW, draw.theme.text(Token::Attention)));
        }
        match &row.body {
            Body::Gap => {
                let who = draw.store.author(draw.of, &row.author);
                lines.push(draw.rule(&words::gap(who.as_str()), muted));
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
            lines.push(Self::header(row, draw));
        }
        if let Some(parent) = &row.reply_to {
            lines.push(draw.quote(parent));
        }
        if let Some(from) = &row.forwarded_from {
            let text = format!("{} {}", words::FORWARDED_FROM, from.as_str());
            lines.push(draw.note(&text, muted));
        }
        if let Some(reply) = &row.repeats {
            let name = draw
                .of
                .community()
                .and_then(|community| draw.store.thread(community, &reply.thread_id))
                .map_or(words::A_THREAD, |thread| thread.name.as_str());
            let name = crate::text::Safe::line(name);
            let text = format!("{} {}", words::REPLIED_IN, name.as_str());
            lines.push(draw.note(&text, muted));
        }
        self.body(row, draw, &mut lines);
        draw.attached(row, &mut lines);
        draw.delivery(row, &mut lines);
        lines
    }

    fn header(row: &Message, draw: &Draw<'_>) -> Line<'static> {
        let muted = draw.theme.text(Token::Muted);
        let name = draw.store.author(draw.of, &row.author);
        // A sender is told by weight; one's own name by its tone as well.
        let name_style = draw
            .theme
            .text(if row.own { Token::Own } else { Token::Body })
            .patch(draw.theme.weight(Modifier::BOLD));
        let time = format_time_short(row.at.cast_unsigned());
        let columns = Columns::of(draw.width, width(&time), width(name.as_str()));
        let mut spans = Vec::new();
        if columns.time {
            spans.push(Span::styled(time, muted));
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(
            fit(name.as_str(), columns.name, draw.theme),
            name_style,
        ));
        if row.pinned && columns.notes {
            spans.push(Span::styled(format!("  {}", words::PINNED), muted));
        }
        Line::from(spans)
    }

    fn body(&self, row: &Message, draw: &Draw<'_>, lines: &mut Vec<Line<'static>>) {
        let muted = draw.theme.text(Token::Muted);
        let room = draw.width.saturating_sub(2).min(MEASURE);
        let said = match &row.body {
            Body::RemovedBy(moderator) => {
                let who = draw.store.author(draw.of, moderator);
                rekindle_client::fmt::removed_by(who.as_str())
            }
            Body::Hidden(_) if !self.revealed.contains(&row.place) => AUTOMOD_BLURRED.to_owned(),
            Body::AwaitsKey => words::WAITING_FOR_KEY.to_owned(),
            Body::Withheld(why) => why.as_str().to_owned(),
            _ => {
                let text = self.text(row).unwrap_or_default();
                if text.is_empty() {
                    return;
                }
                let cells = Cells(u16::try_from(room).unwrap_or(u16::MAX));
                let laid = self
                    .kept
                    .layout(&row.place, text, cells, draw.theme.glyphs());
                let mut marks = Vec::new();
                let selected = self.selected_inside(&row.place);
                let chosen = draw.theme.state(State::Selected);
                for shown in &laid.rows {
                    let mut spans = vec![Span::raw("  ")];
                    let mut column = 2;
                    for piece in &shown.pieces {
                        let style = crate::content::style(piece.look, draw.theme);
                        match &selected {
                            Some(selected) => {
                                let source = piece.source.as_ref();
                                for (part, inside) in parts(&piece.text, source, selected) {
                                    let style = if inside { style.patch(chosen) } else { style };
                                    spans.push(Span::styled(part.to_owned(), style));
                                }
                            }
                            None => spans.extend(self.highlighted(&piece.text, style, draw)),
                        }
                        let cells = width(&piece.text);
                        if let Some(to) = laid.target(piece.look) {
                            marks.push(Mark {
                                line: lines.len(),
                                column,
                                cells,
                                to: to.to_owned(),
                            });
                        }
                        column += cells;
                    }
                    let line = Line::from(spans);
                    // Fill a code row to its end, past its last character.
                    lines.push(if shown.code {
                        line.style(draw.theme.fill(Token::CodeGround))
                    } else {
                        line
                    });
                }
                self.kept
                    .marks
                    .borrow_mut()
                    .insert(row.place.clone(), marks);
                if row.edited {
                    if let Some(line) = lines.last_mut() {
                        line.push_span(Span::styled(format!(" {EDITED}"), muted));
                    }
                }
                return;
            }
        };
        for range in wrap(&said, room) {
            let line = said.get(range).unwrap_or_default();
            lines.push(draw.note(line, muted));
        }
    }

    /// `line` in `style`, with what was searched for marked.
    fn highlighted(&self, line: &str, style: Style, draw: &Draw<'_>) -> Vec<Span<'static>> {
        let mut spans = Vec::new();
        let Some(query) = &self.query else {
            spans.push(Span::styled(line.to_owned(), style));
            return spans;
        };
        // A match is told by reverse as well as by its tone.
        let mark = draw
            .theme
            .text(Token::Warning)
            .patch(draw.theme.weight(Modifier::REVERSED));
        let mut rest = line;
        while let Some(at) = find_ignoring_case(rest, query) {
            let (before, found) = rest.split_at(at.start);
            let (found, after) = found.split_at(at.end - at.start);
            spans.push(Span::styled(before.to_owned(), style));
            spans.push(Span::styled(found.to_owned(), mark));
            rest = after;
        }
        spans.push(Span::styled(rest.to_owned(), style));
        spans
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

/// The day where the user is.
fn day_of(ms: i64) -> String {
    let time = Local.timestamp_millis_opt(ms).single();
    time.map_or_else(String::new, |time| time.format("%A %-d %B %Y").to_string())
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
