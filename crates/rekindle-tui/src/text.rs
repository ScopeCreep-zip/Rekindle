//! Text from other people, and how text fits into cells.
//!
//! A name, a message or a topic is drawn only as [`Safe`], which holds
//! nothing that could move the cursor, change a colour or hide or reorder
//! what follows it.

use std::fmt;
use std::ops::Range;

use rekindle_types::format_chars::is_hidden_format;
use rekindle_utils::text::sanitize_for_display;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Text that does nothing but show itself.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Safe(String);

impl Safe {
    /// `text` with its lines kept.
    #[must_use]
    pub fn block(text: &str) -> Self {
        let shown = sanitize_for_display(text);
        let mut kept = String::with_capacity(shown.len());
        for character in shown.chars() {
            match character {
                '\t' => kept.push_str("    "),
                character if is_hidden_format(character) => {}
                character => kept.push(character),
            }
        }
        Self(kept)
    }

    /// `text` on one line, as a name is shown.
    #[must_use]
    pub fn line(text: &str) -> Self {
        let block = Self::block(text).0;
        Self(block.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What other people wrote stays out of logs.
impl fmt::Debug for Safe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Safe(..)")
    }
}

/// How many cells `text` takes on one line.
#[must_use]
pub fn width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// `text` cut to `cells`, with an ellipsis when some of it is gone.
#[must_use]
pub fn fit(text: &str, cells: usize) -> String {
    if width(text) <= cells {
        return text.to_owned();
    }
    let mut kept = String::new();
    let mut taken = 0;
    for grapheme in text.graphemes(true) {
        let next = width(grapheme);
        if taken + next + 1 > cells {
            break;
        }
        taken += next;
        kept.push_str(grapheme);
    }
    if cells > 0 {
        kept.push('…');
    }
    kept
}

/// Where the lines of `text` begin and end when none is wider than `cells`.
/// A line breaks between words, and inside one only when it is too wide by
/// itself. The space at a break is on neither line.
#[must_use]
pub fn wrap(text: &str, cells: usize) -> Vec<Range<usize>> {
    let cells = cells.max(1);
    let mut lines = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        wrap_line(line, start, cells, &mut lines);
        start += line.len() + 1;
    }
    lines
}

fn wrap_line(line: &str, offset: usize, cells: usize, lines: &mut Vec<Range<usize>>) {
    let (mut begin, mut end, mut taken) = (0, 0, 0);
    for (at, word) in line.split_word_bound_indices() {
        let next = width(word);
        if taken + next <= cells {
            taken += next;
            if !word.trim().is_empty() || begin == at {
                end = at + word.len();
            }
            continue;
        }
        if word.trim().is_empty() {
            // The break takes the place of the space.
            lines.push(offset + begin..offset + end);
            begin = at + word.len();
            (end, taken) = (begin, 0);
            continue;
        }
        if end > begin {
            lines.push(offset + begin..offset + end);
        }
        (begin, taken) = (at, 0);
        for (inner, grapheme) in word.grapheme_indices(true) {
            let next = width(grapheme);
            if taken + next > cells && taken > 0 {
                lines.push(offset + begin..offset + at + inner);
                (begin, taken) = (at + inner, 0);
            }
            taken += next;
        }
        end = at + word.len();
    }
    lines.push(offset + begin..offset + end);
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
