use rekindle_types::config::user::{KeyTables, KeymapPreset};
use tokio::time::Instant;

use super::super::action::{Action, Snapshot};
use super::super::key::Key;
use super::super::keymap::{Keymap, Table};
use super::{Focus, Mode, Overlay, Pressed};

/// A picker with what was typed in it.
#[derive(Debug, PartialEq)]
struct Picker(&'static str);

impl Overlay for Picker {
    fn table(&self) -> Table {
        Table::Picker
    }
}

struct Hand {
    focus: Focus<Picker>,
    keymap: Keymap,
}

impl Hand {
    fn new() -> Self {
        Self {
            focus: Focus::new(Mode::Normal),
            keymap: Keymap::load(KeymapPreset::Default, &KeyTables::new()).0,
        }
    }

    fn types(&mut self, keys: &str) -> Vec<Pressed> {
        Key::parse_chord(keys)
            .expect("keys")
            .into_iter()
            .map(|key| {
                self.focus
                    .press(key, &self.keymap, &Snapshot::default(), Instant::now())
            })
            .collect()
    }

    fn runs(&mut self, keys: &str) -> Vec<Action> {
        self.types(keys)
            .into_iter()
            .filter_map(|pressed| match pressed {
                Pressed::Run(action) => Some(action),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn a_window_chord_runs_one_action_and_returns() {
    let mut hand = Hand::new();
    assert_eq!(
        hand.runs("ctrl-w ctrl-h j"),
        [Action::FocusLeft, Action::Next]
    );
}

#[test]
fn the_last_key_of_a_resize_repeats_until_another_key_is_typed() {
    let mut hand = Hand::new();
    let right = Action::ResizeRight;
    assert_eq!(
        hand.runs("ctrl-w alt-right alt-right alt-right j"),
        [right, right, right, Action::Next]
    );
}

#[test]
fn escape_returns_to_each_picker_as_it_was_left() {
    let mut hand = Hand::new();
    hand.focus.open(Picker("rel"));
    hand.focus.open(Picker("help"));
    hand.types("ctrl-space esc esc");
    assert_eq!(hand.focus.overlays().collect::<Vec<_>>(), [&Picker("rel")]);
    hand.types("esc");
    assert_eq!(hand.focus.back(&Snapshot::default()), None);
}

#[test]
fn the_key_that_ends_a_dead_chord_is_taken_again_by_itself() {
    let mut hand = Hand::new();
    // `g j` is no chord: `j` still moves.
    assert_eq!(hand.runs("g j"), [Action::Next]);
    // And may begin the chord that was meant.
    assert_eq!(hand.runs("g f12 g g"), [Action::First]);
    assert!(hand.focus.chord().is_none());
}

#[test]
fn a_key_that_ends_a_menu_is_not_handed_to_the_pane_beneath() {
    let mut hand = Hand::new();
    let pressed = hand.types("ctrl-w f12");
    assert_eq!(
        pressed.last(),
        Key::parse("f12").map(Pressed::Unbound).as_ref()
    );
    assert!(hand.focus.chord().is_none());
}

#[test]
fn digits_before_a_key_are_a_count_taken_once() {
    let mut hand = Hand::new();
    assert_eq!(hand.runs("1 2 j"), [Action::Next]);
    assert_eq!(hand.focus.take_count(), Some(12));
    assert_eq!(
        hand.focus.take_count(),
        None,
        "a count does not reach the next key"
    );
    assert_eq!(hand.runs("j"), [Action::Next]);
    assert_eq!(hand.focus.take_count(), None);
    // A count never begins with 0, and saturates.
    hand.types("0");
    assert_eq!(hand.focus.count(), None);
    hand.types(&"9 ".repeat(30));
    assert_eq!(hand.focus.count(), Some(u32::MAX));
}

#[test]
fn escape_drops_a_count_and_goes_no_further() {
    let mut hand = Hand::new();
    hand.focus.enter(Mode::Window);
    hand.types("4");
    assert_eq!(hand.types("esc"), [Pressed::Pending]);
    assert_eq!(
        (hand.focus.count(), hand.focus.mode()),
        (None, Mode::Window)
    );
    hand.types("esc");
    assert_eq!(hand.focus.mode(), Mode::Normal);
}

#[test]
fn where_digits_are_text_they_are_not_a_count() {
    let mut hand = Hand::new();
    hand.focus.enter(Mode::Insert);
    assert_eq!(
        hand.types("7"),
        Key::parse("7")
            .map(Pressed::Unbound)
            .into_iter()
            .collect::<Vec<_>>()
    );
    assert_eq!(hand.focus.count(), None);
}

#[test]
fn backspace_in_a_menu_goes_back_one_key() {
    let mut hand = Hand::new();
    hand.types("space w backspace");
    let chord = hand.focus.chord().expect("the first menu");
    assert_eq!((chord.table, chord.typed.len()), (Table::Menu, 0));
}

#[test]
fn cancelling_nested_search_restores_the_menu_and_original_mode() {
    let mut hand = Hand::new();
    hand.focus.enter(Mode::Insert);
    hand.types("ctrl-space");
    hand.focus.open_nested(Picker("search"));
    hand.types("esc");
    let chord = hand.focus.chord().expect("search returns to the sheet");
    assert_eq!(chord.table, Table::Menu);
    assert!(chord.typed.is_empty(), "no key of it is typed");
    hand.types("esc");
    assert_eq!(hand.focus.mode(), Mode::Insert);
    assert!(hand.focus.chord().is_none());
}
