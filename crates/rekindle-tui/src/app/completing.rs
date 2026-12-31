//! Finishing the word being written. What it can become is shown at the
//! cursor and takes no keys but its own: whoever does not want it writes on.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use rekindle_types::subscription_events::ConversationRef;

use super::App;
use crate::a11y::{Node, NodeId, Role};
use crate::input::action::Action;
use crate::input::key::chord_label;
use crate::input::keymap::Table;
use crate::input::mode::Mode;
use crate::overlay::framed;
use crate::pane::completion::{offers, token, Offer, Token};
use crate::pane::list::{width, Item, List, Move, Row};
use crate::words::composer as words;

/// What its node is called.
const KEY: &str = "offers";
/// The narrowest and the widest it is drawn.
const NARROWEST: u16 = 24;
const WIDEST: u16 = 48;

#[derive(Default)]
pub(super) struct Completing {
    list: List,
    bounds: Rect,
    /// The word the list is about.
    about: Option<(ConversationRef, Token)>,
    /// The word that was told to be left alone, by where it begins.
    left: Option<(ConversationRef, usize)>,
}

impl App {
    /// The word being written and what it can become, when that is offered.
    fn offered(&mut self) -> Option<(ConversationRef, Token, Vec<Offer>)> {
        if self.destination().is_some()
            || self.focus.mode() != Mode::Insert
            || self.focus.chord().is_some()
            || self.focus.overlays().next().is_some()
        {
            return None;
        }
        let of = self.conversation()?;
        let Some(token) = self.composers.text(&of).and_then(token) else {
            self.completing.left = None;
            return None;
        };
        if self.completing.left == Some((of.clone(), token.start)) {
            return None;
        }
        let offers = offers(&token, &of, &self.store);
        if offers.is_empty() {
            return None;
        }
        let about = Some((of.clone(), token.clone()));
        if self.completing.about != about {
            self.completing.about = about;
            self.completing.list.restart();
        }
        Some((of, token, offers))
    }

    /// Run `action` when it is for what is offered. Returns whether it was.
    pub(super) fn complete(&mut self, action: Action) -> bool {
        if self.completing.bounds.is_empty() {
            return false;
        }
        let to = match action {
            Action::LineUp => Some(Move::Previous),
            Action::LineDown => Some(Move::Next),
            Action::Send | Action::Complete => None,
            _ => return false,
        };
        let Some((of, token, offers)) = self.offered() else {
            return false;
        };
        let rows: Vec<Row> = offers.iter().map(|offer| offer.row.clone()).collect();
        if let Some(to) = to {
            self.completing.list.go(to, &rows);
            return true;
        }
        let chosen = match self.completing.list.selected(&rows) {
            Some(Item::Entry(at)) => offers.get(*at),
            _ => None,
        };
        if let Some(offer) = chosen {
            let wanted = self.composers.complete(&of, token.start, &offer.text);
            self.want(wanted);
            self.keep_focused();
            self.tell_typing();
        }
        true
    }

    /// Leave the word as it is written. Returns whether anything was offered
    /// for it.
    pub(super) fn leave_word(&mut self) -> bool {
        if self.completing.bounds.is_empty() {
            return false;
        }
        let Some((of, token, _)) = self.offered() else {
            return false;
        };
        self.completing.left = Some((of, token.start));
        true
    }

    /// Take the offer at `cell`. Returns whether the press was on the offers.
    pub(super) fn click_offer(&mut self, cell: (u16, u16)) -> bool {
        if !self.completing.bounds.contains(cell.into()) || self.offered().is_none() {
            return false;
        }
        if self.completing.list.click(cell.1).is_some() {
            self.complete(Action::Complete);
        }
        true
    }

    /// Move through the offers under the wheel without moving the conversation.
    pub(super) fn scroll_offer(&mut self, cell: (u16, u16), action: Action) -> bool {
        if !self.completing.bounds.contains(cell.into()) {
            return false;
        }
        let action = match action {
            Action::Next => Action::LineDown,
            Action::Previous => Action::LineUp,
            _ => return false,
        };
        self.complete(action)
    }

    /// Whether `node` is one of the offers.
    pub(super) fn is_offer(&self, node: NodeId) -> bool {
        self.published
            .ancestry(node)
            .any(|owner| self.published.key(owner) == Some(KEY))
    }

    /// Put the choice on the offer `node`.
    pub(super) fn focus_offer(&mut self, node: NodeId) -> bool {
        let Some(key) = self.published.key(node).map(str::to_owned) else {
            return false;
        };
        let Some((_, _, offers)) = self.offered() else {
            return false;
        };
        let rows: Vec<Row> = offers.into_iter().map(|offer| offer.row).collect();
        key == KEY || self.completing.list.focus_named(&key, &rows)
    }

    /// Draw what is offered over the line the cursor `at` is in.
    pub(super) fn draw_offers(&mut self, at: Option<Position>, buffer: &mut Buffer) {
        self.completing.bounds = Rect::default();
        let Some(at) = at else {
            return;
        };
        let Some((_, token, offers)) = self.offered() else {
            return;
        };
        let stage = self.screen.stage.intersection(*buffer.area());
        let rows: Vec<Row> = offers.into_iter().map(|offer| offer.row).collect();
        let cells = rows
            .iter()
            .map(|row| width(&row.text) + width(&row.right) + 8)
            .max()
            .unwrap_or_default();
        let cells = u16::try_from(cells)
            .unwrap_or(WIDEST)
            .clamp(NARROWEST, WIDEST)
            .min(stage.width);
        let height = u16::try_from(rows.len())
            .unwrap_or(u16::MAX)
            .saturating_add(2)
            .min(at.y.saturating_sub(stage.y));
        // A frame around nothing says less than nothing at all.
        if height < 3 || cells < NARROWEST {
            return;
        }
        let area = Rect {
            x: at.x.min(stage.right() - cells).max(stage.x),
            y: at.y - height,
            width: cells,
            height,
        };
        let key = self
            .keymap
            .chord_for(Table::Insert, Action::Complete, &self.snapshot())
            .map_or_default(|binding| chord_label(&binding.keys));
        let title = words::offered(token.kind);
        let inside = framed(title, &key, &self.theme, area, buffer);
        self.completing.bounds = inside;
        let list = &mut self.completing.list;
        list.draw(&rows, true, &self.theme, inside, buffer);
        // The composer keeps the keyboard: these are beside it.
        let node = Node::new(KEY, Role::List, title)
            .at(area)
            .with(list.nodes(&rows, false));
        self.screen.nodes.push(node);
    }
}

#[cfg(test)]
#[path = "completing_tests.rs"]
mod tests;
