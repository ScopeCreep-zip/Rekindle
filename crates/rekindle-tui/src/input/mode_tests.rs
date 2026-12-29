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
fn backspace_in_a_menu_goes_back_one_key() {
    let mut hand = Hand::new();
    hand.types("space w backspace");
    let chord = hand.focus.chord().expect("the first menu");
    assert_eq!((chord.table, chord.typed.len()), (Table::Menu, 0));
}
