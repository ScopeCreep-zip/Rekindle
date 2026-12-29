//! A list searched by typing. Going to things, the palette, help, every menu
//! and every page are this one, and differ only in their rows.

use std::sync::Arc;

use nucleo::pattern::{CaseMatching, Normalization};
use nucleo::{Config, Nucleo};
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use rekindle_ipc::protocol::IpcRequest;
use rekindle_workspace::target::Target;

use super::{framed, input_line};
use crate::input::action::Action;
use crate::pane::editor::Field;
use crate::pane::list::{Item, List, Move, Row};
use crate::text::width;
use crate::theme::ThemeManager;

/// How long a frame waits for the matcher, in milliseconds.
const PATIENCE: u64 = 10;

/// Something that can be done with a row of a page.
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
    Open(Target),
    Show(super::page::Page),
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
    /// Which page it is, to fill it again when what it shows changed.
    pub page: Option<super::page::Page>,
    query: Field,
    rows: Vec<Row>,
    /// What can be done with [`Item::Entry`] of each number.
    choices: Vec<Vec<Choice>>,
    matcher: Nucleo<usize>,
    shown: Vec<Row>,
    list: List,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Picker {
    /// `notify` is called when a search found more, to draw again.
    #[must_use]
    pub fn new(title: &str, rows: Vec<Row>, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let mut picker = Self {
            title: title.to_owned(),
            page: None,
            query: Field::default(),
            rows: Vec::new(),
            choices: Vec::new(),
            matcher: Nucleo::new(Config::DEFAULT, Arc::clone(&notify), None, 1),
            shown: Vec::new(),
            list: List::default(),
            notify,
        };
        picker.fill(rows, Vec::new());
        picker
    }

    pub fn retitle(&mut self, title: &str) {
        title.clone_into(&mut self.title);
    }

    /// Show other rows, keeping what was typed and chosen.
    pub fn fill(&mut self, rows: Vec<Row>, choices: Vec<Vec<Choice>>) {
        // The old matches stay on screen until the new ones are found.
        self.matcher.restart(false);
        let injector = self.matcher.injector();
        for (at, row) in rows.iter().enumerate() {
            if row.item.is_some() {
                let text = format!("{} {}", row.text, row.detail.as_deref().unwrap_or_default());
                injector.push(at, |_, columns| columns[0] = text.as_str().into());
            }
        }
        self.rows = rows;
        self.choices = choices;
        self.shown.clear();
    }

    /// The same picker about one row: what can be done with it.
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
        let mut picker = Self::new(title, rows, notify);
        picker.choices = choices.into_iter().map(|choice| vec![choice]).collect();
        picker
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

    /// Run `action` when it moves in the list or edits the search. Returns
    /// whether it did.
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
    fn settle(&mut self) {
        let status = self.matcher.tick(PATIENCE);
        if !status.changed && !self.shown.is_empty() {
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
        if status.running {
            (self.notify)();
        }
    }

    #[must_use]
    pub fn chosen(&mut self) -> Option<Item> {
        self.settle();
        self.list.selected(&self.shown).cloned()
    }

    /// What can be done with the entry `at`.
    #[must_use]
    pub fn choices(&self, at: usize) -> &[Choice] {
        self.choices.get(at).map_or(&[], Vec::as_slice)
    }

    pub fn click(&mut self, y: u16) -> Option<Item> {
        self.list.click(y)
    }

    pub fn draw(
        &mut self,
        theme: &ThemeManager,
        area: Rect,
        buffer: &mut Buffer,
    ) -> Option<Position> {
        self.settle();
        let of = self.rows.iter().filter(|row| row.item.is_some()).count();
        let shown = self.shown.iter().filter(|row| row.item.is_some()).count();
        let count = format!("{shown} of {of}");
        let inside = framed(&self.title, &count, theme, area, buffer);
        let line = Rect {
            height: inside.height.min(1),
            ..inside
        };
        let cursor = input_line("> ", &self.query.text, theme, line, buffer);
        let list = Rect {
            y: inside.y + line.height,
            height: inside.height - line.height,
            ..inside
        };
        if self.shown.is_empty() {
            crate::pane::timeline::say("Nothing matches.", theme, list, buffer);
        } else {
            self.list.draw(&self.shown, true, theme, list, buffer);
        }
        cursor
    }

    /// The rows it needs, for its size.
    #[must_use]
    pub fn height(&self) -> usize {
        let details = self.rows.iter().filter(|row| row.detail.is_some()).count();
        self.rows.len() + details + 3
    }

    #[must_use]
    pub fn width(&self) -> usize {
        self.rows
            .iter()
            .map(|row| width(&row.text) + width(&row.right) + 8)
            .max()
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "picker_tests.rs"]
mod tests;
