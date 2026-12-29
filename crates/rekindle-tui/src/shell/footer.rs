//! The last line: the mode, where we are, and the keys that work here. The
//! keys are looked up, never written down, so none of them is a lie.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use crate::input::action::{Action, Snapshot};
use crate::input::key::chord_label;
use crate::input::keymap::{Keymap, Table};
use crate::text::{fit, width};
use crate::theme::ThemeManager;

/// A key and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub action: Action,
    pub keys: String,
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
    theme: &ThemeManager,
    area: Rect,
    buffer: &mut Buffer,
) {
    let muted = theme.style("muted");
    let accent = theme.style("keyword");
    let cells = usize::from(area.width);
    let mut spans = vec![Span::styled(format!(" {mode} "), accent.bold())];
    let mut taken = width(mode) + 2;
    let here = fit(here, cells.saturating_sub(taken) / 2);
    taken += width(&here) + 2;
    spans.push(Span::raw(format!(" {here} ")));
    let shown = hints
        .iter()
        .map(|hint| (hint.keys.as_str(), hint.action.label()))
        .chain(back.map(|label| ("Esc", label)));
    for (keys, label) in shown {
        let next = width(keys) + width(label) + 3;
        if taken + next + 1 > cells {
            if taken < cells {
                spans.push(Span::styled("…", muted));
            }
            break;
        }
        taken += next;
        spans.push(Span::styled(format!("  {keys}"), accent));
        spans.push(Span::styled(format!(" {label}"), muted));
    }
    Line::from(spans).render(area, buffer);
}
