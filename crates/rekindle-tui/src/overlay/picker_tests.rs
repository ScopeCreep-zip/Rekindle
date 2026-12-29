use std::sync::Arc;

use super::Picker;
use crate::input::action::Action;
use crate::pane::list::{Item, Row};

fn picker(names: &[&str]) -> Picker {
    let rows = names
        .iter()
        .enumerate()
        .map(|(at, name)| Row::new(Item::Entry(at), *name))
        .collect();
    Picker::new("Go to", rows, Arc::new(|| {}))
}

/// The matcher runs beside us, so what it found is waited for.
fn until_chosen(picker: &mut Picker, wanted: usize) {
    for _ in 0..500 {
        if picker.chosen() == Some(Item::Entry(wanted)) {
            return;
        }
    }
    panic!("entry {wanted} was never the one chosen");
}

#[test]
fn enter_on_nothing_typed_takes_the_first_row() {
    until_chosen(&mut picker(&["# transport", "# releases"]), 0);
}

#[test]
fn a_sign_narrows_by_kind_and_words_by_name() {
    let mut picker = picker(&["# relay", "@ relja", "~ release planning"]);
    picker.insert("@rel");
    until_chosen(&mut picker, 1);
    assert!(picker.apply(Action::DeleteToLineStart));
    picker.insert("~");
    until_chosen(&mut picker, 2);
}
