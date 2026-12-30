//! A selection inside one message: two ends in the bytes of what was
//! written. What it copies is those bytes, markup between them included.

use std::ops::Range;

use rekindle_types::history_place::HistoryPlace;

use super::Timeline;
use crate::pane::editor::{next, previous, word_end, word_start};
use crate::store::conversation::Conversation;

/// The two ends of a selection inside the message at `place`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Inside {
    pub(super) place: HistoryPlace,
    /// The end that stays.
    anchor: usize,
    /// The end the keys move.
    head: usize,
}

/// How an end moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    WordLeft,
    WordRight,
    /// The end the keys move becomes the other one.
    OtherEnd,
}

/// Why nothing was selected inside a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotInside {
    /// The selection holds more than one message, or none.
    NotOne,
    /// The message has no text this pane may show.
    NoText,
}

impl Inside {
    pub(super) fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

impl Timeline {
    /// Move an end of the selection inside the one message selected. The
    /// first move begins it at the start of the message's text.
    ///
    /// # Errors
    /// The selection is not one message, or the message shows no text.
    pub fn select_inside(&mut self, step: Step, held: &Conversation) -> Result<(), NotInside> {
        let [row] = self.selection(held)[..] else {
            return Err(NotInside::NotOne);
        };
        let text = self.text(row).ok_or(NotInside::NoText)?;
        let mut inside = self
            .inside
            .take()
            .filter(|inside| inside.place == row.place)
            .unwrap_or_else(|| Inside {
                place: row.place.clone(),
                anchor: 0,
                head: 0,
            });
        // An edit can leave an end past the text or inside a character.
        let clamp = |at: usize| {
            let at = at.min(text.len());
            (0..=at)
                .rev()
                .find(|at| text.is_char_boundary(*at))
                .unwrap_or(0)
        };
        (inside.anchor, inside.head) = (clamp(inside.anchor), clamp(inside.head));
        match step {
            Step::Left => inside.head = previous(text, inside.head),
            Step::Right => inside.head = next(text, inside.head),
            Step::WordLeft => inside.head = word_start(text, inside.head),
            Step::WordRight => inside.head = word_end(text, inside.head),
            Step::OtherEnd => std::mem::swap(&mut inside.anchor, &mut inside.head),
        }
        self.inside = Some(inside);
        Ok(())
    }

    /// The bytes selected inside the message at `place`, when a selection
    /// inside it is open.
    #[must_use]
    pub fn selected_inside(&self, place: &HistoryPlace) -> Option<Range<usize>> {
        let inside = self
            .inside
            .as_ref()
            .filter(|inside| inside.place == *place)?;
        Some(inside.range())
    }

    /// What copying takes: the bytes selected inside one message as they
    /// were written, or else the text of each selected message, oldest
    /// first.
    #[must_use]
    pub fn selected_text(&self, held: &Conversation) -> Vec<String> {
        let rows = self.selection(held);
        if let [row] = rows[..] {
            if let (Some(range), Some(text)) = (self.selected_inside(&row.place), self.text(row)) {
                return text.get(range).map(str::to_owned).into_iter().collect();
            }
        }
        rows.into_iter()
            .filter_map(|row| self.text(row).map(str::to_owned))
            .collect()
    }
}

/// `text`, which shows the bytes `source` of what was written, as parts
/// that are inside `selected` or not, in order. A part is cut where the
/// selection ends only when the text shows its bytes one for one; text
/// that does not (an escape, an entity) is selected whole or not at all.
pub(super) fn parts<'a>(
    text: &'a str,
    source: Option<&Range<usize>>,
    selected: &Range<usize>,
) -> Vec<(&'a str, bool)> {
    let Some(source) = source else {
        return vec![(text, false)];
    };
    let (start, end) = (
        selected.start.max(source.start),
        selected.end.min(source.end),
    );
    if start >= end {
        return vec![(text, false)];
    }
    let cut = (start - source.start, end - source.start);
    let one_for_one = source.len() == text.len();
    let pieces = (text.get(..cut.0), text.get(cut.0..cut.1), text.get(cut.1..));
    match pieces {
        (Some(before), Some(inside), Some(after)) if one_for_one => {
            [(before, false), (inside, true), (after, false)]
                .into_iter()
                .filter(|(part, _)| !part.is_empty())
                .collect()
        }
        _ => vec![(text, true)],
    }
}

#[cfg(test)]
#[path = "inside_tests.rs"]
mod tests;
