//! Lines of text as ranges of the text they came from, so a row on screen
//! is always a slice of its source.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::{width, Cells};

/// How a line too long for its row is broken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
    /// Between words; the space at a break is on neither row. A word wider
    /// than the row breaks between characters.
    Prose,
    /// Between characters, every space kept.
    Code,
}

/// Where the rows of `text` begin and end when none is wider than `cells`.
/// A character wider than the row is alone on its row, so every row but an
/// empty line holds at least one character and wrapping always ends.
pub fn wrap(text: &str, cells: Cells, mode: Wrap) -> Vec<Range<usize>> {
    let cells = usize::from(cells).max(1);
    let mut rows = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        match mode {
            Wrap::Prose => prose(line, start, cells, &mut rows),
            Wrap::Code => clusters(line, start, cells, &mut rows),
        }
        start += line.len() + 1;
    }
    rows
}

fn cells_of(text: &str) -> usize {
    usize::from(width(text))
}

/// `line` broken between characters; `offset` is where it starts in the
/// whole text.
fn clusters(line: &str, offset: usize, cells: usize, rows: &mut Vec<Range<usize>>) {
    let (mut begin, mut taken) = (0, 0);
    for (at, cluster) in line.grapheme_indices(true) {
        let next = cells_of(cluster);
        if taken + next > cells && at > begin {
            rows.push(offset + begin..offset + at);
            (begin, taken) = (at, 0);
        }
        taken += next;
    }
    rows.push(offset + begin..offset + line.len());
}

fn prose(line: &str, offset: usize, cells: usize, rows: &mut Vec<Range<usize>>) {
    // `begin..end` is the row being filled; `end` stops before a space that
    // may turn out to be the break.
    let (mut begin, mut end, mut taken) = (0, 0, 0);
    for (at, word) in line.split_word_bound_indices() {
        let next = cells_of(word);
        let space = word.trim().is_empty();
        if taken + next <= cells {
            taken += next;
            if !space || begin == at {
                end = at + word.len();
            }
            continue;
        }
        if space {
            rows.push(offset + begin..offset + end);
            begin = at + word.len();
            (end, taken) = (begin, 0);
            continue;
        }
        if end > begin {
            rows.push(offset + begin..offset + end);
        }
        (begin, taken) = (at, 0);
        for (inner, cluster) in word.grapheme_indices(true) {
            let next = cells_of(cluster);
            if taken + next > cells && at + inner > begin {
                rows.push(offset + begin..offset + at + inner);
                (begin, taken) = (at + inner, 0);
            }
            taken += next;
        }
        end = at + word.len();
    }
    rows.push(offset + begin..offset + end);
}
