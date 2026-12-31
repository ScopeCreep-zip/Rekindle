//! Editing the text of a composer. The text and its caret are the draft;
//! this only knows how each action changes them, and what to undo.

use rekindle_types::draft::Draft;
use unicode_segmentation::UnicodeSegmentation;

use super::list::{width, wrap};
use crate::input::action::Action;

/// How many changes can be undone.
const UNDONE: usize = 100;

/// What undoing and putting back cut text need.
#[derive(Default)]
pub struct Editor {
    before: Vec<Draft>,
    after: Vec<Draft>,
    cut: String,
    /// The last change typed a word that goes on, so it is one undo.
    in_word: bool,
}

impl Editor {
    /// Type `text` at the caret.
    pub fn insert(&mut self, text: &str, draft: &Draft) -> Draft {
        let goes_on = !text.chars().any(char::is_whitespace);
        if !(self.in_word && goes_on) {
            self.remember(draft);
        }
        self.in_word = goes_on;
        self.after.clear();
        let at = caret(draft);
        let (before, after) = draft.text.split_at(at);
        placed(draft, [before, text, after].concat(), at + text.len())
    }

    /// Put `text` in place of what stands between byte `from` and the caret.
    /// It is one step to undo.
    pub fn complete(&mut self, from: usize, text: &str, draft: &Draft) -> Draft {
        self.remember(draft);
        self.in_word = false;
        self.after.clear();
        let after = from_at(&draft.text, caret(draft));
        let whole = [up_to(&draft.text, from), text, after].concat();
        placed(draft, whole, from + text.len())
    }

    /// Run `action` on `draft`, whose lines are `cells` wide on screen.
    /// `None` when it does not edit text.
    pub fn apply(&mut self, action: Action, draft: &Draft, cells: usize) -> Option<Draft> {
        let (text, at) = (draft.text.as_str(), caret(draft));
        let (from, to) = match action {
            Action::CharacterLeft
            | Action::CharacterRight
            | Action::WordLeft
            | Action::WordRight
            | Action::LineUp
            | Action::LineDown
            | Action::LineStart
            | Action::LineEnd => {
                self.in_word = false;
                let to = moved(action, text, at, cells);
                return Some(placed(draft, text.to_owned(), to));
            }
            Action::Newline => return Some(self.insert("\n", draft)),
            Action::PasteCut => {
                let cut = self.cut.clone();
                return Some(self.insert(&cut, draft));
            }
            Action::UndoText => return Some(self.undo(draft)),
            Action::RedoText => return Some(self.redo(draft)),
            Action::DeleteCharacterBack => (previous(text, at), at),
            Action::DeleteCharacter => (at, next(text, at)),
            Action::DeleteWordBack => (word_start(text, at), at),
            Action::DeleteWord => (at, word_end(text, at)),
            Action::DeleteToLineStart => (line_start(text, at), at),
            Action::DeleteToLineEnd => (at, line_end(text, at)),
            _ => return None,
        };
        if from == to {
            return Some(draft.clone());
        }
        self.remember(draft);
        self.in_word = false;
        self.after.clear();
        let one_character = matches!(
            action,
            Action::DeleteCharacterBack | Action::DeleteCharacter
        );
        if !one_character {
            (text.get(from..to).unwrap_or_default()).clone_into(&mut self.cut);
        }
        let kept = [up_to(text, from), from_at(text, to)].concat();
        Some(placed(draft, kept, from))
    }

    fn remember(&mut self, draft: &Draft) {
        if self.before.len() == UNDONE {
            self.before.remove(0);
        }
        self.before.push(draft.clone());
    }

    fn undo(&mut self, draft: &Draft) -> Draft {
        self.in_word = false;
        let Some(earlier) = self.before.pop() else {
            return draft.clone();
        };
        self.after.push(draft.clone());
        earlier
    }

    fn redo(&mut self, draft: &Draft) -> Draft {
        self.in_word = false;
        let Some(later) = self.after.pop() else {
            return draft.clone();
        };
        self.remember(draft);
        later
    }
}

/// Text being typed anywhere but in a conversation's draft, which the Host
/// holds.
#[derive(Default)]
pub struct Field {
    pub text: Draft,
    editor: Editor,
}

impl Field {
    /// `text` with the caret at its end.
    #[must_use]
    pub fn holding(text: &str) -> Self {
        Self {
            text: placed(&Draft::default(), text.to_owned(), text.len()),
            editor: Editor::default(),
        }
    }

    /// Change the text as `change` says. `None` when it does not edit.
    pub fn write(
        &mut self,
        change: impl FnOnce(&mut Editor, &Draft) -> Option<Draft>,
    ) -> Option<()> {
        self.text = change(&mut self.editor, &self.text)?;
        Some(())
    }
}

/// Where the caret stands in the text, in bytes.
#[must_use]
pub fn caret(draft: &Draft) -> usize {
    let nth = usize::try_from(draft.caret).unwrap_or(usize::MAX);
    draft
        .text
        .char_indices()
        .nth(nth)
        .map_or(draft.text.len(), |(at, _)| at)
}

/// The line on screen that holds byte `at`, and the column there, when the
/// text is `cells` wide.
#[must_use]
pub fn on_screen(text: &str, at: usize, cells: usize) -> (usize, usize) {
    let lines = wrap(text, cells);
    let line = lines
        .iter()
        .rposition(|line| line.start <= at)
        .unwrap_or_default();
    let start = lines.get(line).map_or(0, |line| line.start);
    let column = width(text.get(start..at).unwrap_or_default());
    (line, column.min(cells))
}

/// The text before byte `at`. Every `at` here is a character's start, taken
/// from the text itself; one that is not gives the whole text, never a panic.
fn up_to(text: &str, at: usize) -> &str {
    text.get(..at).unwrap_or(text)
}

/// The text from byte `at` on; nothing when `at` is no character's start.
fn from_at(text: &str, at: usize) -> &str {
    text.get(at..).unwrap_or_default()
}

fn placed(draft: &Draft, text: String, at: usize) -> Draft {
    let caret = up_to(&text, at).chars().count();
    Draft {
        text,
        caret: u32::try_from(caret).unwrap_or(u32::MAX),
        reply_to: draft.reply_to.clone(),
    }
}

fn moved(action: Action, text: &str, at: usize, cells: usize) -> usize {
    match action {
        Action::CharacterLeft => previous(text, at),
        Action::CharacterRight => next(text, at),
        Action::WordLeft => word_start(text, at),
        Action::WordRight => word_end(text, at),
        Action::LineStart => line_start(text, at),
        Action::LineEnd => line_end(text, at),
        Action::LineUp => match on_screen(text, at, cells) {
            (0, _) => 0,
            (line, column) => at_column(text, line - 1, column, cells),
        },
        Action::LineDown => {
            let (line, column) = on_screen(text, at, cells);
            at_column(text, line + 1, column, cells)
        }
        _ => at,
    }
}

/// The byte nearest `column` of line `line` on screen; the end when there is
/// no such line.
fn at_column(text: &str, line: usize, column: usize, cells: usize) -> usize {
    let Some(range) = wrap(text, cells).into_iter().nth(line) else {
        return text.len();
    };
    let mut taken = 0;
    let line = text.get(range.clone()).unwrap_or_default();
    for (at, grapheme) in line.grapheme_indices(true) {
        if taken >= column {
            return range.start + at;
        }
        taken += width(grapheme);
    }
    range.end
}

pub(super) fn previous(text: &str, at: usize) -> usize {
    up_to(text, at)
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(start, _)| start)
}

pub(super) fn next(text: &str, at: usize) -> usize {
    from_at(text, at)
        .graphemes(true)
        .next()
        .map_or(text.len(), |grapheme| at + grapheme.len())
}

pub(super) fn word_start(text: &str, at: usize) -> usize {
    up_to(text, at)
        .split_word_bound_indices()
        .rev()
        .find(|(_, word)| !word.trim().is_empty())
        .map_or(0, |(start, _)| start)
}

pub(super) fn word_end(text: &str, at: usize) -> usize {
    from_at(text, at)
        .split_word_bound_indices()
        .find(|(_, word)| !word.trim().is_empty())
        .map_or(text.len(), |(start, word)| at + start + word.len())
}

fn line_start(text: &str, at: usize) -> usize {
    up_to(text, at).rfind('\n').map_or(0, |newline| newline + 1)
}

fn line_end(text: &str, at: usize) -> usize {
    from_at(text, at)
        .find('\n')
        .map_or(text.len(), |newline| at + newline)
}

#[cfg(test)]
#[path = "editor_tests.rs"]
mod tests;
