use rekindle_types::draft::Draft;

use super::Editor;
use crate::input::action::Action;

/// Run `actions` on what typing `text` left, 10 cells wide.
fn after(text: &str, actions: &[Action]) -> (String, u32) {
    let mut editor = Editor::default();
    let mut draft = Draft::default();
    for typed in text.chars() {
        draft = editor.insert(typed.encode_utf8(&mut [0; 4]), &draft);
    }
    for action in actions {
        draft = editor.apply(*action, &draft, 10).expect("it edits text");
    }
    (draft.text, draft.caret)
}

#[test]
fn a_word_is_cut_put_back_and_undone_whole() {
    use Action::{DeleteWordBack, LineStart, PasteCut, RedoText, UndoText};
    assert_eq!(after("one two", &[DeleteWordBack]), ("one ".into(), 4));
    let moved = after("one two", &[DeleteWordBack, LineStart, PasteCut]);
    assert_eq!(moved, ("twoone ".into(), 3));
    assert_eq!(after("one two", &[UndoText]).0, "one ");
    assert_eq!(after("one two", &[UndoText, RedoText]).0, "one two");
}

#[test]
fn the_caret_moves_by_what_is_seen() {
    use Action::{CharacterLeft, DeleteCharacterBack, LineUp};
    // One character on screen, however many are in it.
    assert_eq!(after("ae\u{301}", &[DeleteCharacterBack]), ("a".into(), 1));
    assert_eq!(after("ae\u{301}", &[CharacterLeft]).1, 1);
    // A long line is two on screen, and up goes to the one above.
    assert_eq!(after("one two three", &[LineUp]).1, 5);
}
