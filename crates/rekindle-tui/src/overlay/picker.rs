//! A list shown over the panes and searched by typing. Going to things, the
//! commands, help and every menu are this one, and differ in their rows.

use std::sync::Arc;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;
use ratatui::widgets::Widget;
use rekindle_ipc::protocol::IpcRequest;
use rekindle_workspace::target::Target;

use super::listing::{Details, Listing};
use super::{framed, input_line, prose};
use crate::a11y::{Node, Role};
use crate::input::action::Action;
use crate::pane::list::{width, Item, Row};
use crate::tokens::{Glyph, Theme, Token};
use crate::words::asking as words;

/// Something that can be done with a row.
#[derive(Debug, Clone)]
pub struct Choice {
    pub label: String,
    /// What it does, or why it cannot be done now.
    pub does: Result<Does, String>,
}

#[derive(Debug, Clone)]
pub enum Does {
    Ask(Box<IpcRequest>),
    Copy(String),
    /// Open this address in the browser, once the Host's review is passed.
    Link(String),
    /// Go to this, and to the message of this id in it.
    Open(Target, Option<String>),
    Show(super::page::Page),
    /// Ask for text first, then do what it is for.
    Prompt(super::prompt::Asking),
    /// Make an invite to this community and copy its link.
    Invite(String),
    /// Choose the friend of this key for a new group, or not any more.
    Gather(String),
    /// How the client looks: tried while the cursor is on it, kept when it
    /// is chosen.
    Look(Look),
}

/// One way this client looks or moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    /// The theme of this name.
    Theme(String),
    Chrome(crate::tokens::Chrome),
    Animations(bool),
}

impl Choice {
    #[must_use]
    pub fn ask(label: &str, request: IpcRequest) -> Self {
        Self::new(label, Ok(Does::Ask(Box::new(request))))
    }

    #[must_use]
    pub fn new(label: &str, does: Result<Does, String>) -> Self {
        Self {
            label: label.to_owned(),
            does,
        }
    }
}

pub struct Picker {
    title: String,
    pub listing: Listing,
    query_bounds: Rect,
    saved_look: Option<String>,
}

impl Picker {
    /// `notify` is called when a search found more, to draw again.
    #[must_use]
    pub fn new(title: &str, rows: Vec<Row>, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let mut listing = Listing::new(notify);
        listing.fill(rows, Vec::new());
        Self {
            title: title.to_owned(),
            listing,
            query_bounds: Rect::default(),
            saved_look: None,
        }
    }

    /// Keep the committed value visible while the selected appearance is previewed.
    pub fn preview(&mut self, saved: String) {
        self.saved_look = Some(saved);
    }

    pub fn previews(&self) -> bool {
        self.saved_look.is_some()
    }

    /// The same picker about one thing: what can be done with it.
    #[must_use]
    pub fn about(title: &str, choices: Vec<Choice>, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let rows = choices
            .iter()
            .enumerate()
            .map(|(at, choice)| Row {
                dim: choice.does.is_err(),
                detail: choice.does.as_ref().err().cloned(),
                ..Row::new(Item::Entry(at), choice.label.as_str())
            })
            .collect();
        let mut picker = Self::new(title, Vec::new(), notify);
        let choices = choices.into_iter().map(|choice| vec![choice]).collect();
        picker.listing.fill(rows, choices);
        picker
    }

    /// The picker as a node: its title, what is typed, and every row that
    /// matches, the chosen one having the keyboard.
    #[must_use]
    pub fn node(&self, key: String, area: Rect, focused: bool) -> Node {
        let mut children = vec![self.listing.query_node(self.query_bounds, focused)];
        children.extend(self.listing.nodes(false));
        let mut dialog = Node::new(key, Role::Dialog, self.title.as_str()).at(area);
        dialog.value = Some(match &self.saved_look {
            Some(saved) => {
                let tried = self.listing.chosen_row();
                let tried = tried.map_or("None", |row| row.text.as_str());
                let [saved, tried] = words::trying(saved, tried);
                format!("{saved}. {tried}. {}", self.listing.count())
            }
            None => self.listing.count(),
        });
        dialog.actions = vec!["accept", "escape"];
        dialog.with(children)
    }

    /// Type `text` into the search.
    pub fn insert(&mut self, text: &str) {
        self.listing.insert(text);
    }

    /// Run `action` when it moves in the list or edits the search. Returns
    /// whether it did.
    pub fn apply(&mut self, action: Action) -> bool {
        // The search has the keys already.
        action == Action::Insert || self.listing.apply(action)
    }

    #[must_use]
    pub fn chosen(&mut self) -> Option<Item> {
        self.listing.chosen()
    }

    pub fn draw(&mut self, theme: &Theme, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        self.listing.settle();
        // The count rides in the rule, and says when it is not final.
        let note = if self.previews() {
            self.listing.position()
        } else {
            self.listing.count()
        };
        let mut inside = framed(&self.title, &note, theme, area, buffer);
        if let Some(saved) = &self.saved_look {
            let selected = self
                .listing
                .chosen_row()
                .map_or("None", |row| row.text.as_str());
            let lines = if inside.height >= 6 { 2 } else { 0 };
            for text in words::trying(saved, selected).into_iter().take(lines) {
                if inside.is_empty() {
                    break;
                }
                Line::styled(text, theme.text(Token::Body)).render(
                    Rect {
                        height: 1,
                        ..inside
                    },
                    buffer,
                );
                inside.y += 1;
                inside.height -= 1;
            }
        }
        let line = Rect {
            height: inside.height.min(1),
            ..inside
        };
        self.query_bounds = line;
        let lead = format!("{} ", theme.glyph(Glyph::Bar));
        let cursor = input_line(&lead, self.listing.query(), theme, line, buffer);
        if self.listing.query().text.is_empty() {
            let indent = u16::try_from(width(&lead))
                .unwrap_or(line.width)
                .min(line.width);
            let hint = Rect {
                x: line.x + indent,
                width: line.width - indent,
                ..line
            };
            Line::styled(words::FILTER_HINT, theme.text(Token::Muted)).render(hint, buffer);
        }
        let gap = u16::from(inside.height > 3 && !self.previews());
        let mut list = Rect {
            y: inside.y + line.height + gap,
            height: inside.height - line.height - gap,
            ..inside
        };
        // Diagnostics belong to the highlighted theme, not every row of the catalogue.
        if self.previews() && list.height >= 4 {
            let detail = self
                .listing
                .chosen_row()
                .and_then(|row| row.detail.as_deref())
                .unwrap_or(words::PREVIEW_ONLY);
            let bounds = Rect {
                y: list.bottom() - 2,
                height: 2,
                ..list
            };
            prose(detail, theme.text(Token::Muted), bounds, buffer);
            list.height -= 2;
        }
        let details = if self.previews() {
            Details::OfFacts
        } else {
            Details::OfAll
        };
        self.listing.draw(details, true, theme, list, buffer);
        if self.listing.is_empty() {
            crate::pane::timeline::say(words::NOTHING_MATCHES, theme, list, buffer);
        }
        cursor
    }

    /// The rows it needs, for its size.
    #[must_use]
    pub fn height(&self) -> usize {
        if self.previews() {
            return 16;
        }
        let rows = self.listing.rows();
        let details = rows.iter().filter(|row| row.detail.is_some()).count();
        rows.len() + details + 4
    }

    #[must_use]
    pub fn width(&self) -> usize {
        self.listing
            .rows()
            .iter()
            .map(|row| width(&row.text) + width(&row.right) + 8)
            .max()
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "picker_tests.rs"]
mod tests;
