//! The last line: the mode, where we are, and the keys that work here. The
//! keys are looked up, never written down, so none of them is a lie.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use crate::input::action::{Action, Group, Snapshot};
use crate::input::key::chord_label;
use crate::input::keymap::{Keymap, Table};
use crate::text::{columns as width, cut, Cells, Keep};
use crate::tokens::{Glyph, Theme, Token};

/// A key and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub action: Action,
    pub keys: String,
}

impl Hint {
    /// Whether it acts on what is in the panel that has the keys, and not
    /// on the client: a framed panel says it in its own edge.
    #[must_use]
    pub const fn is_of_panel(&self) -> bool {
        match self.action.group() {
            Group::Messages | Group::Writing | Group::Voice => true,
            Group::Panes
            | Group::Layout
            | Group::Tabs
            | Group::Sessions
            | Group::Go
            | Group::More => false,
        }
    }
}

/// What is worth naming in `table`, the most useful first.
const fn useful(table: Table) -> &'static [Action] {
    match table {
        Table::Normal | Table::Any => &[
            Action::Reconnect,
            Action::ClosePane,
            Action::NextMatch,
            Action::Retry,
            Action::Open,
            Action::Insert,
            Action::Reply,
            Action::Menu,
            Action::GoTo,
            Action::NextAttention,
            Action::Help,
        ],
        Table::Select => &[Action::Copy, Action::Delete, Action::Next, Action::Escape],
        Table::Insert => &[
            Action::Send,
            Action::Newline,
            Action::AlsoToChannel,
            Action::GoTo,
        ],
        Table::Window => &[
            Action::FocusNext,
            Action::SwapRight,
            Action::SplitRight,
            Action::Zoom,
            Action::Minimise,
            Action::Equalise,
            Action::UndoLayout,
            Action::ClosePane,
        ],
        Table::Menu => &[],
        Table::Picker => &[Action::Accept, Action::AcceptBeside, Action::ChangeKey],
        Table::Page => &[
            Action::NextSection,
            Action::PreviousSection,
            Action::Accept,
            Action::Next,
            Action::Search,
            Action::Menu,
            Action::CloseTab,
            Action::NextTab,
        ],
        Table::Overlay => &[Action::Accept, Action::Next, Action::Previous],
    }
}

/// The hints for `table` now, without what would be refused.
#[must_use]
pub fn hints(table: Table, keymap: &Keymap, state: &Snapshot) -> Vec<Hint> {
    useful(table)
        .iter()
        .filter(|action| action.refusal(state).is_none())
        .filter_map(|action| {
            let binding = keymap.chord_for(table, *action, state)?;
            Some(Hint {
                action: *action,
                keys: chord_label(&binding.keys),
            })
        })
        .collect()
}

/// Draw `mode` and `here` on the left and `hints` after them, as many as fit.
pub fn draw(
    mode: &str,
    here: &str,
    hints: &[Hint],
    back: Option<&str>,
    theme: &Theme,
    area: Rect,
    buffer: &mut Buffer,
) {
    let muted = theme.text(Token::Muted);
    let accent = theme.text(Token::Accent);
    let cells = usize::from(area.width);
    // The mode is a filled word in the first cell, in every frame.
    let filled = accent.patch(theme.weight(Modifier::BOLD | Modifier::REVERSED));
    let mut spans = vec![Span::styled(format!(" {mode} "), filled)];
    let mut taken = width(mode) + 2;
    let room = u16::try_from(cells.saturating_sub(taken) / 2).unwrap_or(u16::MAX);
    let here = cut(here, Cells(room), Keep::Start, theme.glyph(Glyph::Cut));
    taken += width(&here) + 2;
    spans.push(Span::styled(format!(" {here} "), theme.text(Token::Body)));
    let shown = back
        .map(|label| (crate::words::shell::ESCAPE, label))
        .into_iter()
        .chain(
            hints
                .iter()
                .map(|hint| (hint.keys.as_str(), hint.action.label())),
        );
    for (keys, label) in shown {
        let next = width(keys) + width(label) + 3;
        if taken + next + 1 > cells {
            // A hint is shown whole or not at all; the mark says some are
            // not shown.
            if taken < cells {
                spans.push(Span::styled(theme.glyph(Glyph::Cut), muted));
            }
            break;
        }
        taken += next;
        spans.push(Span::styled(format!("  {keys}"), accent));
        spans.push(Span::styled(format!(" {label}"), muted));
    }
    Line::from(spans).render(area, buffer);
}
