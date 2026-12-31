//! Dialog-local guidance, resolved from the same bindings that take input.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use super::Over;
use crate::input::action::{Action, Snapshot};
use crate::input::key::chord_label;
use crate::input::keymap::Keymap;
use crate::input::mode::Overlay;
use crate::pane::list::width;
use crate::tokens::{Glyph, Theme, Token};
use crate::words::shell::ESCAPE;

impl Over {
    /// Guidance belongs to the layer that owns input. Escape comes first,
    /// so a narrow dialog always retains its way back.
    pub fn controls(&self, keymap: &Keymap, state: &Snapshot) -> Vec<(String, &'static str)> {
        let mut hints = Vec::new();
        let preview = matches!(self, Self::Picker(picker) if picker.previews());
        if self.closes() {
            hints.push((ESCAPE.to_owned(), if preview { "cancel" } else { "back" }));
        }
        let actions: &[Action] = match self {
            Self::Picker(picker) if picker.previews() => {
                &[Action::Accept, Action::PageDown, Action::PageUp]
            }
            Self::Picker(_) => &[
                Action::Accept,
                Action::Next,
                Action::Previous,
                Action::AcceptBeside,
            ],
            Self::Prompt(prompt) if prompt.pending => &[],
            Self::Prompt(_) => &[Action::Accept],
            Self::Review(_) => &[
                Action::Accept,
                Action::Next,
                Action::Previous,
                Action::PageDown,
                Action::PageUp,
            ],
            Self::Labels(_) => &[],
        };
        hints.extend(actions.iter().filter_map(|action| {
            let binding = keymap.chord_for(self.table(), *action, state)?;
            let label = if matches!(self, Self::Prompt(prompt) if matches!(prompt.asking, super::prompt::Asking::ServiceError(_))) {
                "dismiss"
            } else if preview && *action == Action::Accept {
                "save"
            } else {
                action.label()
            };
            Some((chord_label(&binding.keys), label))
        }));
        hints
    }
}

/// Draw them in the bottom edge of what they are for, in either look.
pub fn draw(hints: &[(String, &'static str)], theme: &Theme, area: Rect, buffer: &mut Buffer) {
    if area.height == 0 || area.width < 4 {
        return;
    }
    let mut left = usize::from(area.width - 4);
    let mut spans = Vec::new();
    for (key, label) in hints {
        let needed = width(key) + width(label) + 3;
        if needed > left {
            if left > 0 {
                spans.push(Span::styled(
                    theme.glyph(Glyph::Cut),
                    theme.text(Token::Muted),
                ));
            }
            break;
        }
        left -= needed;
        spans.push(Span::styled(format!(" {key}"), theme.text(Token::Accent)));
        spans.push(Span::styled(format!(" {label} "), theme.text(Token::Muted)));
    }
    Line::from(spans).render(
        Rect::new(area.x + 2, area.bottom() - 1, area.width - 4, 1),
        buffer,
    );
}
