use rekindle_types::config::user::{KeyTables, KeymapPreset, TuiSection};

use super::super::action::{Action, Snapshot};
use super::super::key::Key;
use super::{Keymap, Problem, Resolved, Table};

const PRESETS: [KeymapPreset; 4] = [
    KeymapPreset::Default,
    KeymapPreset::Vim,
    KeymapPreset::Emacs,
    KeymapPreset::Tmux,
];

fn keys(text: &str) -> Vec<Key> {
    Key::parse_chord(text).expect("a chord")
}

fn chosen(text: &str) -> KeyTables {
    let config: TuiSection = toml::from_str(text).expect("a [tui] section");
    config.keys
}

#[test]
fn every_preset_reads_without_a_mistake() {
    for preset in PRESETS {
        let (_, errors) = Keymap::load(preset, &KeyTables::new());
        assert_eq!(errors, [], "{preset:?}");
    }
}

#[test]
fn the_second_key_of_a_window_chord_works_with_ctrl_still_held() {
    let state = Snapshot::default();
    for preset in PRESETS {
        let (keymap, _) = Keymap::load(preset, &KeyTables::new());
        for key in ["h", "j", "k", "l"] {
            assert_eq!(
                keymap.resolve(Table::Window, &keys(key), &state),
                keymap.resolve(Table::Window, &keys(&format!("ctrl-{key}")), &state),
            );
        }
    }
}

#[test]
fn each_mistake_is_named_and_the_preset_keeps_working() {
    let (keymap, errors) = Keymap::load(
        KeymapPreset::Default,
        &chosen(
            r#"
            [keys.normal]
            "j" = "nxt"
            "hyper-q" = "detach"
            "g" = "last"
            [keys.insert]
            "x" = "detach"
            "#,
        ),
    );
    let problems: Vec<Problem> = errors.into_iter().map(|error| error.problem).collect();
    assert_eq!(problems.len(), 4);
    assert!(problems.contains(&Problem::UnknownAction(Some("next"))));
    assert!(problems.contains(&Problem::UnknownKey));
    assert!(problems.contains(&Problem::IsText));
    assert!(problems
        .iter()
        .any(|problem| matches!(problem, Problem::Clash(_))));
    let state = Snapshot::default();
    assert_eq!(
        keymap.resolve(Table::Normal, &keys("j"), &state),
        Resolved::Run(Action::Next)
    );
    assert_eq!(
        keymap.resolve(Table::Normal, &keys("g"), &state),
        Resolved::More
    );
}

#[test]
fn editing_checks_inactive_conditions_and_overlapping_scopes() {
    let (keymap, errors) = Keymap::load(
        KeymapPreset::Default,
        &chosen(
            r#"
        [keys.normal]
        "ctrl-f12" = [{ do = "themes", when = "thread" }]
    "#,
        ),
    );
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        keymap.resolve(Table::Normal, &keys("ctrl-f12"), &Snapshot::default()),
        Resolved::Nothing
    );
    assert!(keymap
        .bindings_for(Table::Normal, Action::Themes)
        .any(|binding| binding.keys == keys("ctrl-f12")));
    assert_eq!(
        keymap.conflict(Table::Normal, &keys("ctrl-f12"), Action::Settings),
        Some((Table::Normal, Action::Themes))
    );
    assert_eq!(
        keymap.conflict(Table::Any, &keys("ctrl-f12"), Action::Settings),
        Some((Table::Normal, Action::Themes))
    );
    assert_eq!(
        keymap.conflict(Table::Page, &keys("ctrl-f12"), Action::Settings),
        None
    );
    assert_eq!(
        keymap.conflict(Table::Page, &keys("ctrl-c"), Action::Settings),
        Some((Table::Any, Action::Detach))
    );
}
