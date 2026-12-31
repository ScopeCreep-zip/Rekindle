//! Categorical action columns with one shared selection and expanding viewport.

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use crate::a11y::{Node, Role};
use crate::input::action::{Action, Snapshot};
use crate::input::key::chord_label;
use crate::input::keymap::{Keymap, Table};
use crate::pane::list::{fit, width};
use crate::tokens::{Glyph, State, Theme, Token};

#[path = "sheet_catalog.rs"]
mod catalog;
use catalog::Task;

#[cfg(test)]
#[path = "sheet_tests.rs"]
mod tests;

const COMMON: usize = 5;
const COLUMN_WIDTH: u16 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Run(Action),
    Group(Task),
}

impl Target {
    pub fn key(self) -> String {
        match self {
            Self::Run(action) => format!("sheet-action-{}", action.name()),
            Self::Group(group) => group.key().to_owned(),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Run(Action::ItemMenu) => crate::words::asking::THIS_MESSAGE.to_owned(),
            Self::Run(action) => crate::words::sentence(action.label()),
            Self::Group(group) => group.label().to_owned(),
        }
    }
}

#[derive(Debug)]
pub struct Sheet {
    column: usize,
    row: usize,
    rows: [usize; 6],
    offsets: [usize; 6],
    visible_rows: usize,
    first_column: usize,
    revealed: bool,
    expanded: bool,
    hits: Vec<(Rect, Target)>,
    motion: crate::motion::Motions<u8>,
}

impl Sheet {
    pub fn new(still: bool) -> Self {
        Self {
            column: 0,
            row: 0,
            rows: [0; 6],
            offsets: [0; 6],
            visible_rows: COMMON,
            first_column: 0,
            revealed: false,
            expanded: false,
            hits: Vec::new(),
            motion: crate::motion::Motions::new(still),
        }
    }

    pub fn motion(&mut self, still: bool) {
        self.motion = crate::motion::Motions::new(still);
    }

    pub fn moving(&self, now: Duration) -> bool {
        self.motion.moving(now)
    }

    pub const fn revealed(&self) -> bool {
        self.revealed
    }

    pub fn reveal(&mut self) {
        self.revealed = true;
    }

    pub fn layout(&mut self, screen: Rect, _state: &Snapshot, now: Duration) -> Rect {
        let height = if self.expanded {
            screen.height.saturating_mul(4) / 5
        } else {
            9
        }
        .min(screen.height);
        self.visible_rows = usize::from(height.saturating_sub(4));
        let destination = Rect::new(screen.x, screen.bottom() - height, screen.width, height);
        self.motion.introduce(
            screen,
            0,
            Rect::new(screen.x, screen.bottom(), screen.width, 0),
        );
        self.motion.settle(screen, &[(0, destination)], now);
        self.motion.at(&0, now).unwrap_or(destination)
    }

    fn targets() -> impl Iterator<Item = Target> {
        Task::ALL.into_iter().flat_map(|task| {
            std::iter::once(Target::Group(task))
                .chain(task.actions().iter().copied().map(Target::Run))
        })
    }

    pub fn selected(&self, _state: &Snapshot) -> Option<Target> {
        Task::ALL[self.column]
            .actions()
            .get(self.row)
            .copied()
            .map(Target::Run)
    }

    pub fn back(&mut self) -> bool {
        if self.expanded {
            self.expanded = false;
            true
        } else {
            false
        }
    }

    pub fn enter(&mut self, target: Target) -> Option<Target> {
        match target {
            Target::Group(task) => {
                self.column = Task::ALL
                    .iter()
                    .position(|candidate| *candidate == task)
                    .unwrap_or_default();
                self.row = self.rows[self.column];
                self.expanded = true;
                None
            }
            target @ Target::Run(_) => Some(target),
        }
    }

    pub fn navigate(&mut self, action: Action, _state: &Snapshot) {
        self.rows[self.column] = self.row;
        match action {
            Action::CharacterLeft => self.column = self.column.saturating_sub(1),
            Action::CharacterRight => self.column = (self.column + 1).min(Task::ALL.len() - 1),
            Action::Next => {
                if self.row + 1 >= self.visible_rows.min(COMMON) {
                    self.expanded = true;
                }
                self.row = self.row.saturating_add(1);
            }
            Action::Previous => self.row = self.row.saturating_sub(1),
            Action::PageDown => {
                self.expanded = true;
                self.row = self.row.saturating_add(self.visible_rows.max(1));
            }
            Action::PageUp => {
                self.row = self.row.saturating_sub(self.visible_rows.max(1));
                if self.row == 0 {
                    self.expanded = false;
                }
            }
            Action::First => self.row = 0,
            Action::Last => {
                self.row = usize::MAX;
                self.expanded = true;
            }
            _ => {}
        }
        if matches!(action, Action::CharacterLeft | Action::CharacterRight) {
            self.row = self.rows[self.column];
        }
        self.row = self
            .row
            .min(Task::ALL[self.column].actions().len().saturating_sub(1));
    }

    pub fn hit(&self, cell: (u16, u16)) -> Option<Target> {
        self.hits
            .iter()
            .find(|(area, _)| area.contains(cell.into()))
            .map(|(_, target)| *target)
    }

    pub fn focus(&mut self, target: Target, _state: &Snapshot) -> bool {
        for (column, task) in Task::ALL.iter().enumerate() {
            let row = match target {
                Target::Group(group) if group == *task => Some(0),
                Target::Run(action) => task
                    .actions()
                    .iter()
                    .position(|candidate| *candidate == action),
                Target::Group(_) => None,
            };
            if let Some(row) = row {
                self.rows[self.column] = self.row;
                self.column = column;
                self.row = row;
                self.expanded |= row >= COMMON;
                return true;
            }
        }
        false
    }

    /// What a reader of the tree named.
    pub fn named(key: &str) -> Option<Target> {
        Self::targets().find(|target| target.key() == key)
    }

    pub fn draw(
        &mut self,
        state: &Snapshot,
        keymap: &Keymap,
        theme: &Theme,
        area: Rect,
        buffer: &mut Buffer,
    ) -> Node {
        let inside = Rect::new(
            area.x.saturating_add(1),
            area.y.saturating_add(1),
            area.width.saturating_sub(2),
            area.height.saturating_sub(2),
        );
        let columns = usize::from((inside.width / COLUMN_WIDTH).max(1)).min(Task::ALL.len());
        self.first_column = self
            .first_column
            .min(self.column)
            .max(self.column.saturating_add(1).saturating_sub(columns))
            .min(Task::ALL.len().saturating_sub(columns));
        let first = self.first_column;
        let last = (first + columns).min(Task::ALL.len());
        let range = format!(
            "{}{}-{} / {}{}",
            if first > 0 { "< " } else { "" },
            first + 1,
            last,
            Task::ALL.len(),
            if last < Task::ALL.len() { " >" } else { "" }
        );
        super::framed("Actions", &range, theme, area, buffer);
        let column_width = inside.width / u16::try_from(columns).unwrap_or(1);
        let rows = usize::from(inside.height.saturating_sub(2));
        self.hits.clear();
        let mut children = Vec::new();
        for (index, task) in Task::ALL.iter().enumerate() {
            let visible = (first..last).contains(&index) && !inside.is_empty();
            let x = inside.x
                + u16::try_from(index.saturating_sub(first)).unwrap_or_default() * column_width;
            let heading = if visible {
                Rect::new(
                    x,
                    inside.y,
                    column_width.saturating_sub(1),
                    u16::from(inside.height > 0),
                )
            } else {
                Rect::default()
            };
            Line::styled(
                fit(task.label(), usize::from(heading.width), theme),
                theme.text(Token::Accent),
            )
            .render(heading, buffer);
            if !heading.is_empty() {
                self.hits.push((heading, Target::Group(*task)));
            }
            children.push(Node::new(task.key(), Role::Heading, task.label()).at(heading));
            let selected_row = if index == self.column {
                self.row
            } else {
                self.rows[index]
            };
            let logical_rows = self.visible_rows.max(1);
            let start = self.offsets[index]
                .min(selected_row)
                .max(selected_row.saturating_add(1).saturating_sub(logical_rows))
                .min(task.actions().len().saturating_sub(logical_rows));
            if self.visible_rows > 0 {
                self.offsets[index] = start;
            }
            for (row_index, action) in task.actions().iter().copied().enumerate() {
                let row = if visible && (start..start + rows).contains(&row_index) {
                    Rect::new(
                        x,
                        inside.y + 1 + u16::try_from(row_index - start).unwrap_or_default(),
                        column_width.saturating_sub(1),
                        1,
                    )
                } else {
                    Rect::default()
                };
                let target = Target::Run(action);
                let selected = index == self.column && row_index == self.row;
                let refused = action.refusal(state);
                let hint = keymap
                    .chord_for(Table::Menu, action, state)
                    .map_or_default(|binding| chord_label(&binding.keys));
                let hint = fit(&hint, usize::from(row.width).saturating_sub(3), theme);
                let room = usize::from(row.width).saturating_sub(width(&hint) + 3);
                let label = fit(&target.label(), room, theme);
                let gap = room.saturating_sub(width(&label)) + 1;
                let mut style = theme.text(if refused.is_some() {
                    Token::Muted
                } else {
                    Token::Body
                });
                if selected {
                    style = style.patch(theme.state(State::Focused));
                }
                Line::from(vec![
                    Span::styled(
                        format!(
                            "{} {label}{}",
                            if selected {
                                theme.glyph(Glyph::Bar)
                            } else {
                                " "
                            },
                            " ".repeat(gap)
                        ),
                        style,
                    ),
                    Span::styled(hint, style),
                ])
                .render(row, buffer);
                if !row.is_empty() {
                    self.hits.push((row, target));
                }
                let mut node = Node::new(target.key(), Role::Item, target.label()).at(row);
                node.selected = Some(selected);
                node.focused = selected;
                node.actions = vec!["accept"];
                node.value = refused.map(str::to_owned);
                children.push(node);
            }
        }
        if inside.height > 1 {
            if let Some(Target::Run(action)) = self.selected(state) {
                let detail = action.refusal(state).unwrap_or_else(|| action.help());
                let direct = keymap
                    .chord_for(Table::Normal, action, state)
                    .map_or_default(|binding| {
                        format!("  Outside menu: {}", chord_label(&binding.keys))
                    });
                let text = format!("{detail}{direct}");
                Line::styled(
                    fit(&text, usize::from(inside.width), theme),
                    theme.text(Token::Muted),
                )
                .render(
                    Rect::new(inside.x, inside.bottom() - 1, inside.width, 1),
                    buffer,
                );
            }
        }
        let mut hints = vec![(crate::words::shell::ESCAPE.to_owned(), "back")];
        for (action, label) in [
            (Action::Accept, "choose"),
            (Action::CharacterLeft, "left"),
            (Action::CharacterRight, "right"),
            (Action::Next, "down"),
            (Action::Previous, "up"),
            (Action::PageDown, "expand"),
            (Action::PageUp, "collapse"),
            (Action::Palette, "search"),
        ] {
            if let Some(binding) = keymap.chord_for(Table::Menu, action, state) {
                hints.push((chord_label(&binding.keys), label));
            }
        }
        super::controls::draw(&hints, theme, area, buffer);
        let mut node = Node::new("key-menu", Role::List, "Actions")
            .at(area)
            .with(children);
        node.actions = vec![
            "next",
            "previous",
            "character-left",
            "character-right",
            "page-down",
            "page-up",
            "accept",
            "escape",
            "palette",
        ];
        node.value = Some(
            if self.expanded {
                crate::words::overlay::SHEET_EXPANDED
            } else {
                crate::words::overlay::SHEET_COMPACT
            }
            .to_owned(),
        );
        node
    }
}
