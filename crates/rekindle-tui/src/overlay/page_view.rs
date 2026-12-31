//! A page in a tab: its name, its panels, and under them what the row with
//! the cursor means in full. Its keys are moves until its search is opened,
//! which goes through all of the page at once.

use std::sync::Arc;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use super::listing::{Details, Listing};
use super::page::Contents;
use super::page_sections::{Sections, NARROWEST, WIDEST};
use super::{input_line, prose};
use crate::a11y::{Node, Role};
use crate::input::action::Action;
use crate::pane::list::{fit, width, Item, Move, Row};
use crate::shell::Hit;
use crate::tokens::{Glyph, Theme, Token};
use crate::words::{asking as words, fault, overlay};

/// A tab this tall has a line for the page's name and a calm margin.
const AIRY: u16 = 14;
/// The page's name and the empty row under it.
const TITLE_ROWS: u16 = 2;
/// An empty row, and two for what the row with the cursor means. They are
/// kept when it means nothing more, so that nothing moves as it goes.
const MEANING: u16 = 3;

/// How far a page came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Loading,
    Shown,
    Failed,
}

pub struct PageView {
    title: String,
    stage: Stage,
    searching: bool,
    /// The rows that have the keys: of one panel, or of the whole page while
    /// it is searched.
    pub listing: Listing,
    query_bounds: Rect,
    sections: Sections,
    /// The control whose choices are open under it, and its panel's rows
    /// without them.
    expanded: Option<(usize, Listing)>,
    refresh_error: Option<String>,
    status_bounds: Rect,
}

impl PageView {
    /// A page that is asked for and not here yet.
    #[must_use]
    pub fn loading(title: &str, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let mut listing = Listing::new(Arc::clone(&notify));
        listing.fill(vec![Row::note(crate::words::shell::LOADING)], Vec::new());
        Self {
            title: title.to_owned(),
            stage: Stage::Loading,
            searching: false,
            listing,
            query_bounds: Rect::default(),
            sections: Sections::new(notify),
            expanded: None,
            refresh_error: None,
            status_bounds: Rect::default(),
        }
    }

    /// Show `contents`, with the cursor, what is open and the search where
    /// they were.
    pub fn show(&mut self, contents: Contents) {
        let expanded = self.expanded.as_ref().map(|(index, _)| *index);
        let chosen = self.listing.chosen();
        self.collapse();
        self.title = contents.title;
        self.stage = Stage::Shown;
        self.refresh_error = None;
        self.sections
            .fill(contents.rows, contents.choices, &mut self.listing);
        if self.searching {
            self.sections.search(&mut self.listing);
        }
        if let Some(index) = expanded {
            self.expand(index, 0);
            if let Some(chosen) = chosen {
                self.listing.focus_named(&chosen.key());
            }
        }
    }

    /// It could not be loaded. A page that was shown is kept as it was.
    /// Returns whether it was.
    pub fn fail(&mut self, why: &str) -> bool {
        if self.stage == Stage::Shown {
            self.refresh_error = Some(words::not_updated(why));
            return true;
        }
        self.stage = Stage::Failed;
        let rows = vec![
            Row::note(fault::DID_NOT_LOAD),
            Row::note(why),
            Row::new(
                Item::Run(Action::Connection),
                crate::words::sentence(Action::Connection.label()),
            ),
        ];
        self.listing.fill(rows, Vec::new());
        false
    }

    #[must_use]
    pub const fn searching(&self) -> bool {
        self.searching
    }

    /// Find a setting across panels without changing the current selection.
    pub fn setting(&self, wanted: impl Fn(&super::picker::Does) -> bool) -> Option<Item> {
        self.listing.item_for(wanted)
    }

    pub fn search(&mut self) {
        self.collapse();
        self.sections.search(&mut self.listing);
        self.searching = true;
    }

    /// Leave the search, then what it narrowed the page to. Returns whether
    /// there was either.
    pub fn stop_search(&mut self) -> bool {
        if std::mem::take(&mut self.searching) {
            if self.listing.query().text.is_empty() {
                self.sections.end_search(&mut self.listing);
            }
            return true;
        }
        // What the search found is what was looked for: its panel is where
        // the page goes on.
        let found = self.listing.chosen();
        if !self.listing.clear_query() {
            return false;
        }
        self.sections.end_search(&mut self.listing);
        if let Some(found) = found {
            self.sections.focus_named(&found.key(), &mut self.listing);
        }
        true
    }

    /// Type `text` into the search, opening it.
    pub fn insert(&mut self, text: &str) {
        if !self.searching {
            self.search();
        }
        self.listing.insert(text);
    }

    /// Run `action` when it is for the page. Returns whether it was. A move
    /// never chooses: past the end of a panel it goes into the next.
    pub fn apply(&mut self, action: Action) -> bool {
        if matches!(action, Action::NextSection | Action::PreviousSection)
            && !self.searching
            && self.sections.is_board()
        {
            self.collapse();
            self.sections
                .cycle(action == Action::NextSection, &mut self.listing);
            return true;
        }
        let sideways = matches!(action, Action::CharacterLeft | Action::CharacterRight);
        if sideways && !self.searching && self.sections.is_board() {
            self.collapse();
            self.sections
                .sideways(action == Action::CharacterRight, &mut self.listing);
            return true;
        }
        let Some(to) = Move::of(action) else {
            return self.searching && self.listing.apply(action);
        };
        if self.listing.browse(to) {
            return true;
        }
        let down = match to {
            Move::Next | Move::PageDown(_) => true,
            Move::Previous | Move::PageUp(_) => false,
            Move::First | Move::Last | Move::FirstUnread => return true,
        };
        if self.expanded.is_none() {
            self.sections.onward(down, &mut self.listing);
        }
        true
    }

    /// Put the cursor on what a reader of the tree named.
    pub fn focus_named(&mut self, key: &str) -> bool {
        // What is open stays open while the cursor goes within its panel.
        if self.listing.focus_named(key) {
            return true;
        }
        self.collapse();
        let found = self.sections.focus_named(key, &mut self.listing);
        if found {
            self.searching = false;
        }
        found
    }

    /// Open the choices of the control `index` under it, the cursor on the
    /// one `selected`.
    pub fn expand(&mut self, index: usize, selected: usize) {
        self.collapse();
        // A control found by the search is opened where it stands.
        if !self.sections.is_board() {
            self.searching = false;
            self.listing.clear_query();
            self.sections.end_search(&mut self.listing);
        }
        if !self
            .sections
            .focus_named(&Item::Entry(index).key(), &mut self.listing)
        {
            return;
        }
        if let Some(expanded) = self.listing.expanded(index, selected) {
            let previous = std::mem::replace(&mut self.listing, expanded);
            self.expanded = Some((index, previous));
        }
    }

    /// Close the choices that are open. Returns whether there were any.
    pub fn collapse(&mut self) -> bool {
        let Some((_, previous)) = self.expanded.take() else {
            return false;
        };
        self.listing = previous;
        true
    }

    /// What the choice under the cursor does, while choices are open.
    pub fn inline_choice(&mut self) -> Option<&super::picker::Does> {
        self.expanded.as_ref()?;
        self.listing.chosen_does()
    }

    pub fn click(&mut self, cell: (u16, u16)) -> Option<Item> {
        if !self.sections.is_board() {
            return self.listing.click(cell);
        }
        let panel = self.sections.panel_at(cell)?;
        if !self.sections.has_keys(panel) {
            self.collapse();
        }
        self.sections.click(cell, &mut self.listing)
    }

    pub fn draw(&mut self, theme: &Theme, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        let area = area.intersection(*buffer.area());
        self.query_bounds = Rect::default();
        self.status_bounds = Rect::default();
        self.listing.settle();
        let board = self.sections.is_board();
        let mut body = if board {
            self.sections.block(area, &self.listing)
        } else {
            let width = area.width.min(WIDEST);
            Rect {
                x: area.x + (area.width - width) / 2,
                width,
                ..area
            }
        };
        let airy = area.height >= AIRY;
        let top = Rect {
            height: u16::from(airy),
            ..body
        };
        if airy {
            body.y += TITLE_ROWS;
            body.height -= TITLE_ROWS;
        }
        if let Some(error) = &self.refresh_error {
            self.status_bounds = Rect {
                height: body.height.min(1),
                ..body
            };
            Line::styled(error.as_str(), theme.text(Token::Warning))
                .render(self.status_bounds, buffer);
            body.y += self.status_bounds.height;
            body.height -= self.status_bounds.height;
        }
        let mut cursor = None;
        if !board && (self.searching || !self.listing.query().text.is_empty()) {
            let line = Rect {
                height: body.height.min(1),
                ..body
            };
            self.query_bounds = line;
            let lead = format!("{} ", theme.glyph(Glyph::Bar));
            let at = input_line(&lead, self.listing.query(), theme, line, buffer);
            cursor = at.filter(|_| self.searching);
            let taken = (line.height + u16::from(airy)).min(body.height);
            body.y += taken;
            body.height -= taken;
        }
        let meaning = if airy {
            body.height -= MEANING;
            Rect {
                y: body.bottom() + 1,
                height: MEANING - 1,
                ..body
            }
        } else {
            Rect::default()
        };
        let mut note = String::new();
        if board {
            if self.sections.draw(theme, body, buffer, &mut self.listing) {
                let (at, of) = self.sections.position();
                note = overlay::page(at, of);
            }
        } else {
            self.listing
                .draw(Details::OfFacts, true, theme, body, buffer);
            if self.listing.is_empty() {
                crate::pane::timeline::say(words::NOTHING_MATCHES, theme, body, buffer);
            }
            if !self.query_bounds.is_empty() {
                note = self.listing.count();
            }
        }
        if !top.is_empty() {
            self.head(&note, theme, top, buffer);
        }
        // A fact says what it means where it stands, unless that is longer
        // than a line there.
        let row = self.listing.chosen_row().filter(|row| {
            let means = row.detail.as_deref().map_or(0, width);
            row.item.is_some() || row.alias.is_some() || means + 6 > usize::from(NARROWEST)
        });
        if let Some(detail) = row.and_then(|row| row.detail.as_deref().or(row.alias.as_deref())) {
            let text = Rect {
                x: meaning.x + 1.min(meaning.width),
                width: meaning.width.saturating_sub(2),
                ..meaning
            };
            prose(detail, theme.text(Token::Muted), text, buffer);
        }
        cursor
    }

    /// The page's name, and at the other end how much of it is in view.
    fn head(&self, note: &str, theme: &Theme, area: Rect, buffer: &mut Buffer) {
        let cells = usize::from(area.width.saturating_sub(4));
        let title = fit(&self.title, cells.saturating_sub(width(note) + 1), theme);
        let gap = cells.saturating_sub(width(&title) + width(note));
        Line::from(vec![
            Span::styled(
                format!("  {title}"),
                theme.text(Token::Body).patch(theme.weight(Modifier::BOLD)),
            ),
            Span::raw(" ".repeat(gap)),
            Span::styled(note.to_owned(), theme.text(Token::Muted)),
        ])
        .render(area, buffer);
    }

    /// The page as a node: its panels in order and their rows under them,
    /// or while it is searched the search and what it found.
    #[must_use]
    pub fn node(&self, area: Rect) -> Node {
        let mut children = if self.sections.is_board() {
            self.sections.nodes(&self.listing)
        } else {
            let mut children = Vec::new();
            if !self.query_bounds.is_empty() {
                children.push(self.listing.query_node(self.query_bounds, self.searching));
            }
            children.extend(self.listing.nodes(!self.searching));
            children
        };
        if let Some(error) = &self.refresh_error {
            children.push(
                Node::new("refresh-status", Role::Item, error.as_str()).at(self.status_bounds),
            );
        }
        let mut node = Node::new(
            Hit::DestinationContent.key(),
            Role::Pane,
            self.title.as_str(),
        )
        .at(area);
        node.focused = !children
            .iter()
            .any(|child| child.focused || child.children.iter().any(|row| row.focused));
        node.actions = vec![
            "accept",
            "next",
            "previous",
            "character-left",
            "character-right",
            "next-section",
            "previous-section",
            "page-down",
            "page-up",
            "first",
            "last",
            "search",
            "escape",
            "close-tab",
        ];
        node.with(children)
    }
}

#[cfg(test)]
#[path = "page_view_tests.rs"]
mod tests;
