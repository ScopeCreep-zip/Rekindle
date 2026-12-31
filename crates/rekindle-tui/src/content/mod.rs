//! What someone wrote, as rows. The text is parsed once as markdown, with
//! the place of every piece in what was written, and laid out by the one
//! wrapper. Markup is not shown; what it means is. Every piece of a row
//! knows the bytes it shows, so what is copied is what was written.

mod bare;
mod blocks;
pub mod code;
pub mod marks;
pub mod picture;
mod rows;

use std::ops::Range;

use ratatui::style::{Modifier, Style};

use crate::text::Cells;
use crate::tokens::{Glyphs, Theme, Token};

pub use blocks::DEEPEST;
use code::Tone;

/// What a piece of a row is, beyond its letters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Look {
    pub role: Role,
    pub strong: bool,
    pub emphasis: bool,
    pub struck: bool,
    /// Code within a line.
    pub code: bool,
    pub link: bool,
    /// Which of the text's links it is part of, from 1; 0 for none. The
    /// number is that of [`Rendered::targets`].
    pub to: u16,
    /// What part of a line of code it is.
    pub tone: code::Tone,
}

/// The kind of block a piece belongs to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Body,
    Heading,
    /// A line of a code block: every space is kept.
    Code,
    /// Not written by anyone: a list's mark, a quotation's bar, a rule, a
    /// table's seam, where a link goes. Never copied.
    Chrome,
}

/// Some letters of one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub look: Look,
    /// The bytes of what was written that this shows; none for chrome.
    pub source: Option<Range<usize>>,
}

/// One row on screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub pieces: Vec<Piece>,
    /// The row is on the ground of code, to its end.
    pub code: bool,
}

/// A link in what was written: where it goes, and the rows that show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub to: String,
    pub rows: Range<usize>,
}

/// What was written, laid out for one width.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rendered {
    pub rows: Vec<Row>,
    pub links: Vec<Link>,
    /// Where each link goes, in the order [`Look::to`] numbers them from 1.
    pub targets: Vec<String>,
}

/// `source` as blocks, with every address written out in its prose a link.
fn parsed(source: &str) -> blocks::Parsed {
    let mut parsed = blocks::parse(source);
    bare::mark(&mut parsed, source);
    parsed
}

/// Lay `source` out in `cells`.
pub fn render(source: &str, cells: Cells, glyphs: Glyphs) -> Rendered {
    rows::lay_out(&parsed(source), source, cells, glyphs)
}

/// Where the links of `source` go, each once, paragraph by paragraph.
pub fn links(source: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for (_, to) in parsed(source).links {
        if !found.contains(&to) {
            found.push(to);
        }
    }
    found
}

/// Whether `source` can hold a link at all, without parsing it.
#[must_use]
pub fn may_link(source: &str) -> bool {
    source.contains("://") || source.contains("](")
}

impl Rendered {
    /// Where the link a piece of this look is part of goes.
    #[must_use]
    pub fn target(&self, look: Look) -> Option<&str> {
        let nth = usize::from(look.to).checked_sub(1)?;
        self.targets.get(nth).map(String::as_str)
    }

    /// What was written that `rows` show, as it was written: from the first
    /// byte any of them shows to the last, markup between them included.
    /// Rows that show nothing of it (a rule, a blank) give nothing.
    pub fn copy<'a>(&self, source: &'a str, rows: Range<usize>) -> &'a str {
        let shown = self
            .rows
            .get(rows)
            .into_iter()
            .flatten()
            .flat_map(|row| &row.pieces)
            .filter_map(|piece| piece.source.clone());
        let (mut start, mut end) = (usize::MAX, 0);
        for range in shown {
            start = start.min(range.start);
            end = end.max(range.end);
        }
        source.get(start..end).unwrap_or_default()
    }
}

/// The style of a piece. Weight carries what it can, so that a piece reads
/// with no colour: strong is bold, emphasis italic, a link underlined.
pub fn style(look: Look, theme: &Theme) -> Style {
    // A part of code is told by weight first: a word of the language is
    // bold, a comment recedes and leans, and only a value has a tone.
    let token = match (look.role, look.link, look.tone) {
        (Role::Chrome, ..) => Token::Faint,
        (_, true, _) => Token::Link,
        (_, false, Tone::Comment) => Token::Muted,
        (_, false, Tone::Literal) => Token::CodeLiteral,
        (Role::Body | Role::Heading | Role::Code, false, Tone::Plain | Tone::Keyword) => {
            Token::Body
        }
    };
    let mut weight = Modifier::empty();
    if look.strong || look.role == Role::Heading || look.tone == Tone::Keyword {
        weight |= Modifier::BOLD;
    }
    if look.emphasis || look.tone == Tone::Comment {
        weight |= Modifier::ITALIC;
    }
    if look.struck {
        weight |= Modifier::CROSSED_OUT;
    }
    if look.link {
        weight |= Modifier::UNDERLINED;
    }
    let text = theme.text(token).patch(theme.weight(weight));
    if look.code || look.role == Role::Code {
        text.patch(theme.fill(Token::CodeGround))
    } else {
        text
    }
}

#[cfg(test)]
#[path = "content_tests.rs"]
mod tests;
