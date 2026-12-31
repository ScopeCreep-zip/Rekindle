//! Rows that are searched by typing, and what each can do. A picker shows
//! them over the panes and a page in a tab of its own; what is typed, found
//! and chosen is kept here, the same for both.

use std::sync::Arc;

use nucleo::pattern::{CaseMatching, Normalization};
use nucleo::{Config, Nucleo};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use rekindle_types::draft::Draft;

use super::picker::{Choice, Does};
use crate::a11y::{Node, Role};
use crate::input::action::Action;
use crate::pane::editor::Field;
use crate::pane::list::{Item, List, Move, Row};
use crate::tokens::Theme;
use crate::words::asking as words;

/// How long a frame waits for the matcher, in milliseconds.
const PATIENCE: u64 = 10;

/// Which rows are drawn with their second line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Details {
    OfAll,
    /// Only of what can be read and not chosen: nobody has to go to a fact
    /// to be told what it means.
    OfFacts,
}

/// Whether `row` is drawn with its second line.
const fn has_detail(row: &Row, details: Details) -> bool {
    row.detail.is_some()
        && match details {
            Details::OfAll => true,
            Details::OfFacts => row.item.is_none(),
        }
}

pub struct Listing {
    query: Field,
    rows: Vec<Row>,
    /// What can be done with [`Item::Entry`] of each number.
    choices: Vec<Vec<Choice>>,
    matcher: Nucleo<usize>,
    shown: Vec<Row>,
    list: List,
    notify: Arc<dyn Fn() + Send + Sync>,
    /// The matcher has not been through every row yet: the count shown is
    /// of what it found so far.
    matching: bool,
    /// Rows were given that the matcher has not looked at.
    stale: bool,
}

impl Listing {
    /// `notify` is called when a search found more, to draw again.
    #[must_use]
    pub fn new(notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            query: Field::default(),
            rows: Vec::new(),
            choices: Vec::new(),
            matcher: Nucleo::new(Config::DEFAULT, Arc::clone(&notify), None, 1),
            shown: Vec::new(),
            list: List::default(),
            notify,
            matching: false,
            stale: true,
        }
    }

    /// Show other rows, keeping what was typed and chosen.
    pub fn fill(&mut self, rows: Vec<Row>, choices: Vec<Vec<Choice>>) {
        self.matcher.restart(false);
        let injector = self.matcher.injector();
        for (at, row) in rows.iter().enumerate() {
            if row.item.is_some() || !row.heading {
                // An action is found by its name in a keymap as well.
                let name = match &row.item {
                    Some(Item::Run(action)) => action.name(),
                    _ => row.alias.as_deref().unwrap_or_default(),
                };
                let detail = row.detail.as_deref().unwrap_or_default();
                let text = format!("{} {} {detail} {name}", row.text, row.right);
                injector.push(at, |_, columns| columns[0] = text.as_str().into());
            }
        }
        self.rows = rows;
        self.choices = choices;
        self.stale = true;
    }

    #[must_use]
    pub fn query(&self) -> &Draft {
        &self.query.text
    }

    /// Type `text` into the search.
    pub fn insert(&mut self, text: &str) {
        let line = text.replace('\n', " ");
        let written = self
            .query
            .write(|editor, draft| Some(editor.insert(&line, draft)));
        if written.is_some() {
            self.search();
        }
    }

    /// Empty the search. Returns whether anything was in it.
    pub fn clear_query(&mut self) -> bool {
        if self.query.text.text.is_empty() {
            return false;
        }
        self.query = Field::default();
        let chosen = self.chosen();
        self.search();
        // What the search found is what was being looked for.
        if let Some(item) = chosen {
            self.focus_named(&item.key());
        }
        true
    }

    /// Go through everything there is to read. Returns whether the cursor
    /// moved: at an end it does not.
    pub fn browse(&mut self, to: Move) -> bool {
        self.settle();
        self.list.browse(to, &self.shown)
    }

    /// Run `action` when it moves between what can be chosen or edits the
    /// search. Returns whether it did.
    pub fn apply(&mut self, action: Action) -> bool {
        if let Some(to) = Move::of(action) {
            self.settle();
            self.list.go(to, &self.shown);
            return true;
        }
        let before = self.query.text.text.clone();
        let written = self
            .query
            .write(|editor, draft| editor.apply(action, draft, usize::MAX));
        if self.query.text.text != before {
            self.search();
        }
        written.is_some()
    }

    fn search(&mut self) {
        let (_, words) = self.kind_and_words();
        let words = words.to_owned();
        self.matcher
            .pattern
            .reparse(0, &words, CaseMatching::Smart, Normalization::Smart, false);
        self.list.restart();
        self.stale = true;
    }

    /// A first `#`, `@`, `~` or `!` narrows by kind: the sign the rows of
    /// that kind begin with.
    fn kind_and_words(&self) -> (Option<char>, &str) {
        let query = self.query.text.text.trim();
        let mut characters = query.chars();
        match characters.next() {
            Some(sign @ ('#' | '@' | '~' | '!')) => (Some(sign), characters.as_str().trim()),
            _ => (None, query),
        }
    }

    /// Take what the matcher found so far.
    pub fn settle(&mut self) {
        let status = self.matcher.tick(PATIENCE);
        self.matching = status.running;
        if !status.changed && !self.stale {
            return;
        }
        let (kind, words) = self.kind_and_words();
        let is_kind = |row: &Row| kind.is_none_or(|sign| row.text.starts_with(sign));
        self.shown = if words.is_empty() && kind.is_none() {
            // Nothing typed: every row, with its headings, in its own order.
            self.rows.clone()
        } else {
            self.matcher
                .snapshot()
                .matched_items(..)
                .filter_map(|found| self.rows.get(*found.data))
                .filter(|row| is_kind(row))
                .cloned()
                .collect()
        };
        self.stale = status.running;
        if status.running {
            (self.notify)();
        }
    }

    #[must_use]
    pub fn chosen(&mut self) -> Option<Item> {
        self.settle();
        self.list.selected(&self.shown).cloned()
    }

    /// The row the cursor is on, also one that can only be read.
    #[must_use]
    pub fn chosen_row(&self) -> Option<&Row> {
        self.list.selected_row(&self.shown)
    }

    /// What can be done with the entry `at`.
    #[must_use]
    pub fn choices(&self, at: usize) -> &[Choice] {
        self.choices.get(at).map_or(&[], Vec::as_slice)
    }

    /// Expand one control's choices directly below it, with independent input state.
    pub fn expanded(&self, at: usize, selected: usize) -> Option<Self> {
        let choices = self.choices(at);
        if choices.len() < 2 {
            return None;
        }
        let position = self
            .rows
            .iter()
            .position(|row| row.item == Some(Item::Entry(at)))?;
        let mut rows = self.rows.clone();
        let mut actions = self.choices.clone();
        let first = actions.len();
        let options = choices.iter().enumerate().map(|(index, choice)| Row {
            dim: choice.does.is_err(),
            detail: match &choice.does {
                Ok(_) => self.rows[position].detail.clone(),
                Err(reason) => Some(reason.clone()),
            },
            ..Row::new(Item::Entry(first + index), format!("  {}", choice.label))
        });
        let under = position + 1;
        rows.splice(under..under, options);
        actions.extend(choices.iter().cloned().map(|choice| vec![choice]));
        let mut expanded = Self::new(Arc::clone(&self.notify));
        expanded.fill(rows, actions);
        expanded.focus_named(&Item::Entry(first + selected.min(choices.len() - 1)).key());
        Some(expanded)
    }

    /// The one thing the chosen row does, when it does one.
    #[must_use]
    pub fn chosen_does(&mut self) -> Option<&Does> {
        let Some(Item::Entry(at)) = self.chosen() else {
            return None;
        };
        match self.choices(at) {
            [only] => only.does.as_ref().ok(),
            _ => None,
        }
    }

    /// The first row that can do what `wanted` names.
    #[must_use]
    pub fn item_for(&self, wanted: impl Fn(&Does) -> bool) -> Option<Item> {
        self.choices
            .iter()
            .position(|choices| {
                choices
                    .iter()
                    .any(|choice| choice.does.as_ref().is_ok_and(&wanted))
            })
            .map(Item::Entry)
    }

    /// Choose what is drawn at the cell. One beside the list chooses nothing.
    pub fn click(&mut self, cell: (u16, u16)) -> Option<Item> {
        self.list
            .area()
            .contains(cell.into())
            .then(|| self.list.click(cell.1))
            .flatten()
    }

    /// Put the cursor on the row named `key`, and do nothing with it.
    pub fn focus_named(&mut self, key: &str) -> bool {
        self.settle();
        self.list.focus_named(key, &self.shown)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// How many of the rows are found, in words.
    #[must_use]
    pub fn count(&self) -> String {
        let choices = |rows: &[Row]| rows.iter().filter(|row| row.item.is_some()).count();
        words::matched(choices(&self.shown), choices(&self.rows), self.matching)
    }

    /// Selected result position, distinct from the search match count.
    pub fn position(&self) -> String {
        let selected = self.chosen_row().and_then(|row| row.item.as_ref());
        let rows: Vec<_> = self
            .shown
            .iter()
            .filter_map(|row| row.item.as_ref())
            .collect();
        let position = selected
            .and_then(|item| rows.iter().position(|held| *held == item))
            .map_or(0, |index| index + 1);
        format!("{position}/{}", rows.len())
    }

    /// Every row there is, for the size of what shows them.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The rows of the screen all of it takes.
    #[must_use]
    pub fn height(&self, details: Details, width: u16) -> u16 {
        self.rows
            .iter()
            .map(|row| {
                if row.raster || has_detail(row, details) {
                    row.height(width)
                } else {
                    1
                }
            })
            .fold(0_u16, u16::saturating_add)
    }

    /// Draw the rows found. `focused` says whether they have the keys.
    pub fn draw(
        &mut self,
        details: Details,
        focused: bool,
        theme: &Theme,
        area: Rect,
        buffer: &mut Buffer,
    ) {
        let rows: Vec<Row> = self
            .shown
            .iter()
            .map(|row| {
                let mut row = row.clone();
                if !has_detail(&row, details) {
                    row.detail = None;
                }
                row
            })
            .collect();
        self.list.draw(&rows, focused, theme, area, buffer);
    }

    #[must_use]
    pub fn nodes(&self, focused: bool) -> Vec<Node> {
        self.list.nodes(&self.shown, focused)
    }

    /// The search as a node drawn at `bounds`.
    #[must_use]
    pub fn query_node(&self, bounds: Rect, focused: bool) -> Node {
        let mut query = Node::new("query", Role::Composer, words::QUERY).at(bounds);
        query.value = Some(self.query.text.text.clone());
        query.focused = focused;
        query.actions = vec!["insert"];
        query
    }
}
