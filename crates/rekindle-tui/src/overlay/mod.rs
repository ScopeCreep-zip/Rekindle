//! What is shown over the panes and takes the keys. Each owns its own search,
//! choice and text, so closing the one above finds it as it was.

pub mod key_menu;
pub mod labels;
pub mod page;
pub mod picker;
pub mod places;
pub mod prompt;
pub mod review;
pub mod toast;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Block, Clear, Widget};
use rekindle_types::draft::Draft;

use self::labels::Labels;
use self::picker::Picker;
use self::prompt::Prompt;
use self::review::Review;
use crate::input::keymap::Table;
use crate::input::mode::Overlay;
use crate::pane::editor::{caret, on_screen};
use crate::text::fit;
use crate::theme::ThemeManager;

/// The widest an overlay is drawn.
const WIDEST: u16 = 78;

pub enum Over {
    Picker(Box<Picker>),
    Prompt(Box<Prompt>),
    Review(Box<Review>),
    Labels(Labels),
}

impl Overlay for Over {
    fn table(&self) -> Table {
        match self {
            Self::Picker(_) | Self::Prompt(_) => Table::Picker,
            Self::Review(review) if review.takes_text() => Table::Picker,
            Self::Review(_) | Self::Labels(_) => Table::Overlay,
        }
    }

    fn closes(&self) -> bool {
        !matches!(self, Self::Review(review) if review.held.cancel_sends)
    }
}

impl Over {
    /// Where it is drawn on `screen`. The labels are drawn on the panes.
    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        let width = match self {
            Self::Picker(picker) => u16::try_from(picker.width()).unwrap_or(WIDEST).max(48),
            Self::Prompt(_) => 60,
            Self::Review(_) => WIDEST,
            Self::Labels(_) => return Rect::default(),
        }
        .min(WIDEST)
        .min(screen.width);
        let height = match self {
            Self::Picker(picker) => picker.height(),
            Self::Prompt(_) => 3,
            Self::Review(review) => review.height(width),
            Self::Labels(_) => 0,
        };
        let height = u16::try_from(height)
            .unwrap_or(u16::MAX)
            .min(screen.height.saturating_sub(2))
            .max(3);
        Rect {
            x: screen.x + (screen.width - width) / 2,
            // Above the middle, so that a list grows without its top moving.
            y: screen.y + (screen.height.saturating_sub(height)) / 3,
            width,
            height: height.min(screen.height),
        }
    }

    pub fn draw(
        &mut self,
        theme: &ThemeManager,
        area: Rect,
        buffer: &mut Buffer,
    ) -> Option<Position> {
        match self {
            Self::Picker(picker) => picker.draw(theme, area, buffer),
            Self::Prompt(prompt) => prompt.draw(theme, area, buffer),
            Self::Review(review) => review.draw(theme, area, buffer),
            Self::Labels(_) => None,
        }
    }

    /// Text typed or pasted.
    pub fn insert(&mut self, text: &str) {
        match self {
            Self::Picker(picker) => picker.insert(text),
            Self::Prompt(prompt) => {
                let line = text.replace('\n', " ");
                prompt
                    .field
                    .write(|editor, draft| Some(editor.insert(&line, draft)));
            }
            Self::Review(review) => review.insert(text),
            Self::Labels(_) => {}
        }
    }
}

/// Clear `area` and draw a frame with `title` and `note` on it. Returns what
/// is inside.
fn framed(title: &str, note: &str, theme: &ThemeManager, area: Rect, buffer: &mut Buffer) -> Rect {
    Clear.render(area, buffer);
    let cells = usize::from(area.width.saturating_sub(4));
    let title = fit(title, cells.saturating_sub(crate::text::width(note) + 1));
    let mut block = Block::bordered()
        .border_set(*theme.lines())
        .title(format!(" {title} "))
        .border_style(theme.focused_border())
        .style(Style::new().bg(theme.color("bg.base")));
    if !note.is_empty() {
        block = block.title(Line::raw(format!(" {note} ")).right_aligned());
    }
    let inside = block.inner(area);
    block.render(area, buffer);
    inside
}

/// One line of text being typed after `lead`. Returns where the cursor goes.
fn input_line(
    lead: &str,
    draft: &Draft,
    theme: &ThemeManager,
    area: Rect,
    buffer: &mut Buffer,
) -> Option<Position> {
    let cells = usize::from(area.width).saturating_sub(crate::text::width(lead) + 1);
    let at = caret(draft);
    let (_, column) = on_screen(&draft.text, at, usize::MAX);
    // The text moves left so that the caret is on screen.
    let skipped = column.saturating_sub(cells);
    let mut hidden = 0;
    let start = draft
        .text
        .char_indices()
        .find(|(_, character)| {
            let passed = hidden >= skipped;
            hidden += crate::text::width(character.encode_utf8(&mut [0; 4]));
            passed
        })
        .map_or(draft.text.len(), |(at, _)| at);
    let text = fit(draft.text.get(start..).unwrap_or_default(), cells + 1);
    let style = Style::new().fg(theme.color("text.primary"));
    Line::styled(format!("{lead}{text}"), style).render(area, buffer);
    let before = crate::text::width(draft.text.get(start..at).unwrap_or_default());
    let x = area.x + u16::try_from(crate::text::width(lead) + before).ok()?;
    (!area.is_empty()).then_some(Position {
        x: x.min(area.right() - 1),
        y: area.y,
    })
}
