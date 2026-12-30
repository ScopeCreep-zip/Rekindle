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
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Widget};
use rekindle_types::draft::Draft;

use self::labels::Labels;
use self::picker::Picker;
use self::prompt::Prompt;
use self::review::Review;
use crate::a11y::Node;
use crate::input::keymap::Table;
use crate::input::mode::Overlay;
use crate::pane::editor::{caret, on_screen};
use crate::pane::list::{fit, width};
use crate::tokens::{Glyph, State, Theme, Token};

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

    pub fn draw(&mut self, theme: &Theme, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        match self {
            Self::Picker(picker) => picker.draw(theme, area, buffer),
            Self::Prompt(prompt) => prompt.draw(theme, area, buffer),
            Self::Review(review) => review.draw(theme, area, buffer),
            Self::Labels(_) => None,
        }
    }

    /// What it shows, as a node keyed `key`. `focused` says whether it is
    /// the one on top, which has the keyboard. The labels are marks on the
    /// panes, which are in the tree themselves.
    #[must_use]
    pub fn node(&self, key: String, area: Rect, focused: bool) -> Option<Node> {
        match self {
            Self::Picker(picker) => Some(picker.node(key, area, focused)),
            Self::Prompt(prompt) => Some(prompt.node(key, area, focused)),
            Self::Review(review) => Some(review.node(key, area, focused)),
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

/// Clear `area` and set a layer on it: a ground one step off, and one rule
/// across its top that carries `title` and `note`. No box is drawn. Where a
/// terminal cannot show the ground, a second rule closes it below. Returns
/// what is inside: a cell in from every side.
fn framed(title: &str, note: &str, theme: &Theme, area: Rect, buffer: &mut Buffer) -> Rect {
    Clear.render(area, buffer);
    buffer.set_style(area, theme.on(Token::Body, Token::Raised));
    let cells = usize::from(area.width.saturating_sub(4));
    let title = fit(title, cells.saturating_sub(width(note) + 1), theme);
    let note = if note.is_empty() {
        String::new()
    } else {
        format!(" {note} ")
    };
    let rule = theme.glyph(Glyph::Rule);
    let line = theme.text(Token::Line);
    let rest = usize::from(area.width).saturating_sub(width(&title) + 2 + width(&note));
    let top = Line::from(vec![
        Span::styled(format!(" {title} "), theme.state(State::Focused)),
        Span::styled(rule.repeat(rest), line),
        Span::styled(note, theme.text(Token::Muted)),
    ]);
    top.render(
        Rect {
            height: area.height.min(1),
            ..area
        },
        buffer,
    );
    if !theme.depth().shows_fills() && area.height > 1 {
        let below = rule.repeat(usize::from(area.width));
        buffer.set_string(area.x, area.bottom().saturating_sub(1), below, line);
    }
    Rect {
        x: area.x.saturating_add(1),
        y: area.y.saturating_add(1),
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

/// One line of text being typed after `lead`. Returns where the cursor goes.
fn input_line(
    lead: &str,
    draft: &Draft,
    theme: &Theme,
    area: Rect,
    buffer: &mut Buffer,
) -> Option<Position> {
    let cells = usize::from(area.width).saturating_sub(width(lead) + 1);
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
            hidden += width(character.encode_utf8(&mut [0; 4]));
            passed
        })
        .map_or(draft.text.len(), |(at, _)| at);
    let text = fit(
        draft.text.get(start..).unwrap_or_default(),
        cells + 1,
        theme,
    );
    Line::from(vec![
        Span::styled(lead.to_owned(), theme.text(Token::Accent)),
        Span::styled(text, theme.text(Token::Body)),
    ])
    .render(area, buffer);
    let before = width(draft.text.get(start..at).unwrap_or_default());
    let x = area.x + u16::try_from(width(lead) + before).ok()?;
    (!area.is_empty()).then_some(Position {
        x: x.min(area.right().saturating_sub(1)),
        y: area.y,
    })
}
