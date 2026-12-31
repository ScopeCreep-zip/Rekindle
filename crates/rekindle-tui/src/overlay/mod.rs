//! What is shown over the panes and takes the keys. Each owns its own search,
//! choice and text, so closing the one above finds it as it was.

pub mod controls;
pub mod key_menu;
pub mod labels;
pub mod listing;
pub mod page;
mod page_sections;
pub mod page_view;
pub mod picker;
pub mod places;
pub mod prompt;
pub mod review;
pub mod sheet;
pub mod toast;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Widget};
use rekindle_types::draft::Draft;
use unicode_segmentation::UnicodeSegmentation;

use self::labels::Labels;
use self::picker::Picker;
use self::prompt::Prompt;
use self::review::Review;
use crate::a11y::Node;
use crate::input::keymap::Table;
use crate::input::mode::Overlay;
use crate::pane::editor::{caret, on_screen};
use crate::pane::list::{fit, width, wrap};
use crate::shell::frame::Frames;
use crate::tokens::{Chrome, Glyph, State, Theme, Token};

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
        if let Self::Picker(picker) = self {
            if picker.previews() {
                let width = screen.width.min(56);
                let height = screen.height.saturating_sub(2).min(16);
                return Rect {
                    x: screen.right().saturating_sub(width),
                    y: screen
                        .bottom()
                        .saturating_sub(height + u16::from(screen.height > 0)),
                    width,
                    height,
                };
            }
        }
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
            Self::Prompt(prompt) => prompt.height(width),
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
                if !prompt.takes_text() {
                    return;
                }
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

/// Clear a raised surface and apply the selected chrome. Both looks reserve
/// the same content area, so changing chrome preserves the layout.
pub(crate) fn framed(
    title: &str,
    note: &str,
    theme: &Theme,
    area: Rect,
    buffer: &mut Buffer,
) -> Rect {
    surface(title, note, State::Focused, theme, area, buffer)
}

/// Notices share the surface geometry without claiming keyboard focus.
fn surface(
    title: &str,
    note: &str,
    state: State,
    theme: &Theme,
    area: Rect,
    buffer: &mut Buffer,
) -> Rect {
    let area = area.intersection(*buffer.area());
    if area.is_empty() {
        return area;
    }
    Clear.render(area, buffer);
    buffer.set_style(area, theme.on(Token::Body, Token::Raised));
    if theme.chrome() == Chrome::Pipes {
        let mut frame = Frames::new(area);
        frame.around(area);
        if state == State::Focused {
            frame.ring(area);
        }
        frame.draw(theme, buffer);
    }
    let cells = usize::from(area.width.saturating_sub(4));
    let note = fit(note, cells / 2, theme);
    let title = fit(title, cells.saturating_sub(width(&note) + 1), theme);
    let note = if note.is_empty() {
        String::new()
    } else {
        format!(" {note} ")
    };
    let rule = theme.glyph(Glyph::Rule);
    let line = theme.text(Token::Line);
    let inset = u16::from(theme.chrome() == Chrome::Pipes);
    let top_width = area.width.saturating_sub(inset * 2);
    let rest = usize::from(top_width).saturating_sub(width(&title) + 2 + width(&note));
    let top = Line::from(vec![
        Span::styled(
            format!(" {title} "),
            theme.text(Token::Muted).patch(theme.state(state)),
        ),
        Span::styled(rule.repeat(rest), line),
        Span::styled(note, theme.text(Token::Muted)),
    ]);
    top.render(
        Rect {
            x: area.x.saturating_add(inset),
            width: top_width,
            height: area.height.min(1),
            ..area
        },
        buffer,
    );
    if theme.chrome() == Chrome::Quiet && !theme.depth().shows_fills() && area.height > 1 {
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

/// `text` broken between words into the rows of `area`. Returns how many it
/// took; what does not fit is not drawn.
pub(crate) fn prose(text: &str, style: Style, area: Rect, buffer: &mut Buffer) -> u16 {
    let mut taken = 0;
    for range in wrap(text, usize::from(area.width)) {
        if taken >= area.height {
            break;
        }
        let row = Rect::new(area.x, area.y + taken, area.width, 1);
        let line = text.get(range).unwrap_or_default().trim_end().to_owned();
        Line::styled(line, style).render(row, buffer);
        taken += 1;
    }
    taken
}

/// One line of text being typed after `lead`. Returns where the cursor goes.
fn input_line(
    lead: &str,
    draft: &Draft,
    theme: &Theme,
    area: Rect,
    buffer: &mut Buffer,
) -> Option<Position> {
    let area = area.intersection(*buffer.area());
    if area.is_empty() {
        return None;
    }
    let cells = usize::from(area.width).saturating_sub(width(lead) + 1);
    let at = caret(draft);
    let (_, column) = on_screen(&draft.text, at, usize::MAX);
    // The text moves left so that the caret is on screen.
    let skipped = column.saturating_sub(cells);
    let mut hidden = 0;
    let start = draft
        .text
        .grapheme_indices(true)
        .find(|(_, grapheme)| {
            let passed = hidden >= skipped;
            hidden += width(grapheme);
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
