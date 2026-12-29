use std::collections::BTreeMap;

use rekindle_types::config::user::{KeyRules, KeymapPreset};
use tokio::time::Instant;

use super::entries;
use crate::input::action::Snapshot;
use crate::input::key::Key;
use crate::input::keymap::{Keymap, Table};
use crate::input::mode::{Focus, Mode};
use crate::overlay::Over;

/// What the menu lists, reached by the key a user opens it with.
fn listed(keymap: &Keymap) -> Vec<(String, String)> {
    let mut focus: Focus<Over> = Focus::new(Mode::Normal);
    let state = Snapshot::default();
    let space = Key::parse("space").expect("a key");
    focus.press(space, keymap, &state, Instant::now());
    entries(focus.chord().expect("the menu"), keymap, &state)
        .into_iter()
        .map(|entry| (entry.keys, entry.label))
        .collect()
}

#[test]
fn a_family_shares_a_row_until_one_of_its_keys_is_unbound() {
    let (mut keymap, errors) = Keymap::load(KeymapPreset::Default, &BTreeMap::new());
    assert_eq!(errors, []);
    let together = ("h j k l".to_owned(), "focus".to_owned());
    assert!(listed(&keymap).contains(&together));
    let none = KeyRules::Always("none".to_owned());
    keymap
        .bind(Table::Menu, "k", &none, true)
        .expect("a key can be unbound");
    let listed = listed(&keymap);
    assert!(!listed.contains(&together));
    assert!(listed.contains(&("h".to_owned(), "focus left".to_owned())));
}
