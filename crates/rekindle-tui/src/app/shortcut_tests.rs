use super::App;
use crate::input::action::{Action, Snapshot};
use crate::input::key::Key;
use crate::input::keymap::{Keymap, Resolved, Table};
use crate::overlay::prompt::Asking;
use crate::overlay::Over;

fn app(path: &std::path::Path) -> App {
    let mut app = super::tabs_tests::app();
    app.config_path(Some(path.to_owned()));
    app
}

fn select_shortcut(app: &mut App, action: Action, table: Table) {
    let Some(Over::Picker(picker)) = app.focus.top() else {
        panic!("shortcut chooser is open")
    };
    let item = picker
        .listing
        .item_for(|does| {
            matches!(does,
                crate::overlay::picker::Does::Prompt(Asking::Key(bound, scope))
                    if *bound == action && *scope == table
            )
        })
        .expect("configured shortcut is discoverable regardless of current context");
    assert!(picker.listing.focus_named(&item.key()));
}

#[tokio::test]
async fn shortcut_journey_retains_search_scope_and_selection_after_cancel_and_save() {
    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[tui]\n").expect("configuration");
    let mut app = app(&path);
    app.show(crate::overlay::page::Page::Settings);
    app.act(Action::Shortcuts);
    select_shortcut(&mut app, Action::NextSection, Table::Page);
    let Some(Over::Picker(picker)) = app.focus.top() else {
        panic!("chooser")
    };
    picker.listing.insert("next-section");
    select_shortcut(&mut app, Action::NextSection, Table::Page);
    let selected = match app.focus.top() {
        Some(Over::Picker(picker)) => picker.chosen(),
        _ => panic!("chooser"),
    };
    for save in [false, true] {
        app.act(Action::Accept);
        assert_eq!(
            app.focus.overlays().count(),
            1,
            "editor replaces the chooser"
        );
        let Some(Over::Prompt(prompt)) = app.focus.top() else {
            panic!("editor")
        };
        assert!(matches!(
            prompt.asking,
            Asking::Key(Action::NextSection, Table::Page)
        ));
        prompt.field = crate::pane::editor::Field::holding("ctrl-f12");
        app.act(if save { Action::Accept } else { Action::Escape });
        let Some(Over::Picker(picker)) = app.focus.top() else {
            panic!("return to chooser")
        };
        assert_eq!(picker.listing.query().text, "next-section");
        assert_eq!(picker.chosen(), selected);
        if save {
            assert!(picker
                .listing
                .chosen_row()
                .expect("selected row")
                .right
                .contains("F12"));
        }
    }
    let config = rekindle_client::config::load(Some(&path)).expect("reload");
    let (keymap, errors) = Keymap::load(config.tui.keymap, &config.tui.keys);
    assert!(errors.is_empty(), "{errors:?}");
    let keys = Key::parse_chord("ctrl-f12").expect("chord");
    assert_eq!(
        keymap.resolve(Table::Page, &keys, &Snapshot::default()),
        Resolved::Run(Action::NextSection)
    );
    assert_eq!(
        keymap.resolve(Table::Normal, &keys, &Snapshot::default()),
        Resolved::Nothing
    );
    app.act(Action::Escape);
    assert!(app.focus.top().is_none());
    assert_eq!(
        app.destination().expect("settings retained").page,
        crate::overlay::page::Page::Settings
    );
}

#[tokio::test]
async fn shortcut_conflicts_keep_the_editor_and_never_overwrite_other_actions() {
    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    let original = "[tui]\n";
    std::fs::write(&path, original).expect("configuration");
    let mut app = app(&path);
    for (table, chord) in [
        (Table::Normal, "j"),
        (Table::Page, "ctrl-c"),
        (Table::Normal, "g"),
    ] {
        app.prompt(Asking::Key(Action::Themes, table), chord);
        app.act(Action::Accept);
        let Some(Over::Prompt(prompt)) = app.focus.top() else {
            panic!("conflict retains proposal")
        };
        assert_eq!(prompt.field.text.text, chord);
        assert!(prompt
            .error
            .as_deref()
            .expect("conflict explained")
            .contains("overlaps"));
        app.act(Action::Escape);
    }
    assert_eq!(
        std::fs::read_to_string(path).expect("configuration"),
        original
    );
}

#[tokio::test]
async fn accepting_a_shortcut_persists_the_literal_chord_and_reloads_its_action() {
    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "# retained\n[tui]\nanimations = false\n").expect("configuration");
    let mut app = app(&path);
    app.prompt(Asking::Key(Action::Themes, Table::Normal), "ctrl-f12");
    app.act(Action::Accept);
    assert!(app.focus.top().is_none());
    let keys = Key::parse_chord("ctrl-f12").expect("chord");
    let state = Snapshot::default();
    assert_eq!(
        app.keymap.resolve(Table::Normal, &keys, &state),
        Resolved::Run(Action::Themes)
    );
    let config = rekindle_client::config::load(Some(&path)).expect("reload configuration");
    let (keymap, errors) = Keymap::load(config.tui.keymap, &config.tui.keys);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        keymap.resolve(Table::Normal, &keys, &state),
        Resolved::Run(Action::Themes)
    );
    assert!(!config.tui.animations);
    assert!(std::fs::read_to_string(path)
        .expect("stored config")
        .contains("# retained"));
}

#[tokio::test]
async fn failed_shortcut_save_retains_input_without_changing_the_live_binding() {
    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[invalid").expect("invalid configuration");
    let mut app = app(&path);
    let keys = Key::parse_chord("ctrl-f12").expect("chord");
    let state = Snapshot::default();
    let before = app.keymap.resolve(Table::Normal, &keys, &state);
    app.prompt(Asking::Key(Action::Themes, Table::Normal), "ctrl-f12");
    app.act(Action::Accept);
    assert_eq!(app.keymap.resolve(Table::Normal, &keys, &state), before);
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("failed save retains the editor")
    };
    assert_eq!(prompt.field.text.text, "ctrl-f12");
    assert_eq!(
        std::fs::read_to_string(&path).expect("unchanged config"),
        "[invalid"
    );
    std::fs::write(&path, "[tui]\n").expect("repair configuration");
    app.act(Action::Accept);
    assert!(app.focus.top().is_none());
    assert_eq!(
        app.keymap.resolve(Table::Normal, &keys, &state),
        Resolved::Run(Action::Themes)
    );
}

#[tokio::test]
async fn reserved_shortcuts_preserve_the_proposal_and_configuration() {
    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    let original = "[tui]\nanimations = false\n";
    std::fs::write(&path, original).expect("configuration");
    let mut app = app(&path);
    app.prompt(Asking::Key(Action::Themes, Table::Normal), "esc");
    app.act(Action::Accept);
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("invalid chord retains the editor")
    };
    assert_eq!(prompt.field.text.text, "esc");
    assert_eq!(
        std::fs::read_to_string(path).expect("unchanged config"),
        original
    );
}
