//! What is being written, shown as it is written: every byte stays where
//! it was typed, and each is told apart as what it says or as the markup
//! around what it says. Nothing is hidden, so nothing moves and the caret
//! is where the text is.

use std::ops::Range;

use super::blocks::{Block, Run};
use super::{Look, Role};

/// `range` without the backticks around code within a line: a run of such
/// code is the bytes of its whole span, and the backticks are its markup.
fn unfenced(source: &str, range: &Range<usize>, look: Look) -> Range<usize> {
    let inline = look.code && look.role != Role::Code;
    let Some(whole) = source.get(range.clone()).filter(|_| inline) else {
        return range.clone();
    };
    let fence = whole.len() - whole.trim_start_matches('`').len();
    if fence * 2 >= whole.len() {
        return range.clone();
    }
    range.start + fence..range.end - fence
}

/// The bytes of `source` that are what it says, in order, each with how
/// it looks once read. Every byte outside them is markup.
pub fn said(source: &str) -> Vec<(Range<usize>, Look)> {
    let parsed = super::parsed(source);
    let mut found: Vec<(Range<usize>, Look)> = Vec::new();
    let mut take = |run: &Run| {
        if let (Some(range), false) = (&run.source, run.look.role == Role::Chrome) {
            found.push((unfenced(source, range, run.look), run.look));
        }
    };
    for block in &parsed.blocks {
        match block {
            Block::Text { runs, .. } => runs.iter().for_each(&mut take),
            Block::Code { lines, .. } => lines.iter().for_each(&mut take),
            Block::Table { rows, .. } => rows.iter().flatten().flatten().for_each(&mut take),
            Block::Rule => {}
        }
    }
    found.sort_by_key(|(range, _)| (range.start, range.end));
    found
}

/// `row` of the source in parts, in order and covering it: a look where
/// the part is what is said, none where it is markup.
pub fn parts(
    row: &Range<usize>,
    said: &[(Range<usize>, Look)],
) -> Vec<(Range<usize>, Option<Look>)> {
    let mut out = Vec::new();
    let mut at = row.start;
    for (range, look) in said {
        let (start, end) = (range.start.max(at), range.end.min(row.end));
        if start >= end {
            continue;
        }
        if start > at {
            out.push((at..start, None));
        }
        out.push((start..end, Some(*look)));
        at = end;
    }
    if at < row.end {
        out.push((at..row.end, None));
    }
    out
}

/// The bytes of the paragraph of `source` that byte `at` is in: from the
/// empty line before it to the empty line after it.
pub fn paragraph(source: &str, at: usize) -> Range<usize> {
    let at = at.min(source.len());
    let before = source.get(..at).and_then(|before| before.rfind("\n\n"));
    let after = source.get(at..).and_then(|after| after.find("\n\n"));
    before.map_or(0, |found| found + 2)..after.map_or(source.len(), |found| at + found)
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
