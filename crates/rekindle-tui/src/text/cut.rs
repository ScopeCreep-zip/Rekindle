//! Text cut to fit, always marked, never inside a character.

use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;

use super::{width, Cells};

/// Which end of a cut text stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// A name keeps its beginning.
    Start,
    /// What grows at its end keeps its end.
    End,
}

/// The longest run of whole characters from the kept end that fits `cells`.
/// The walk sums characters, which is a guess where characters join, so the
/// run it finds is measured whole and shortened until it fits.
fn fitting(text: &str, cells: Cells, keep: Keep) -> &str {
    let room = usize::from(cells);
    let clusters: Vec<&str> = match keep {
        Keep::Start => text.graphemes(true).collect(),
        Keep::End => text.graphemes(true).rev().collect(),
    };
    let (mut guess, mut taken) = (0, 0);
    for cluster in &clusters {
        taken += usize::from(width(cluster));
        if taken > room {
            break;
        }
        guess += 1;
    }
    let part = |count: usize| {
        let bytes: usize = clusters
            .iter()
            .take(count)
            .map(|cluster| cluster.len())
            .sum();
        match keep {
            Keep::Start => text.get(..bytes),
            Keep::End => text.get(text.len().saturating_sub(bytes)..),
        }
    };
    (0..=guess)
        .rev()
        .filter_map(part)
        .find(|part| width(part) <= cells)
        .unwrap_or("")
}

/// `text` in at most `cells`. Text that fits is returned as it is; text that
/// does not loses whole characters from the end that is not kept, and
/// `mark` stands where they were. With no room for the mark, nothing is
/// shown.
pub fn cut<'a>(text: &'a str, cells: Cells, keep: Keep, mark: &str) -> Cow<'a, str> {
    if width(text) <= cells {
        return Cow::Borrowed(text);
    }
    let marked = width(mark);
    if marked > cells {
        return Cow::Borrowed("");
    }
    let kept = fitting(text, cells.saturating_sub(marked), keep);
    Cow::Owned(match keep {
        Keep::Start => format!("{kept}{mark}"),
        Keep::End => format!("{mark}{kept}"),
    })
}
