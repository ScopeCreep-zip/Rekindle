//! Seeing every shortcut and giving an action another one. The keymap says
//! what a chord may be; what is here asks, keeps it, and goes back to where
//! it was asked from.

use rekindle_types::config::user::KeyRules;

use super::App;
use crate::input::action::Action;
use crate::input::key::{chord_label, Key};
use crate::input::keymap::{KeymapError, Table};
use crate::overlay::picker::{Choice, Does, Picker};
use crate::overlay::prompt::Asking;
use crate::overlay::toast::Level;
use crate::overlay::Over;
use crate::pane::list::{Item, Row};
use crate::words::{asking as words, sentence, shortcuts};

impl App {
    /// Editing a shortcut never runs the action whose key is being changed.
    pub(super) fn pick_shortcuts(&mut self) {
        let mut rows = Vec::new();
        let mut choices = Vec::new();
        for table in Table::ALL {
            for action in Action::ALL {
                let keys = self.keys_of(table, *action);
                if keys.is_empty() {
                    continue;
                }
                rows.push(Row {
                    right: keys,
                    detail: Some(shortcuts::edits(table, action.help())),
                    alias: Some(format!("{} {}", table.name(), action.name())),
                    ..Row::new(Item::Entry(choices.len()), sentence(action.label()))
                });
                choices.push(vec![Choice::new(
                    shortcuts::CHANGE_SHORTCUT,
                    Ok(Does::Prompt(Asking::Key(*action, table))),
                )]);
            }
        }
        self.pick_with(shortcuts::ALL_SHORTCUTS, rows, choices);
    }

    /// The chords that run `action` in `table`, as they are shown.
    fn keys_of(&self, table: Table, action: Action) -> String {
        let chords = self.keymap.bindings_for(table, action);
        let labels: Vec<_> = chords.map(|binding| chord_label(&binding.keys)).collect();
        labels.join(", ")
    }

    /// Return to the same search, selection and scroll with the newly effective keys.
    pub(super) fn restore_shortcuts(&mut self, mut picker: Box<Picker>) {
        let mut rows = picker.listing.rows().to_vec();
        let mut choices = Vec::new();
        for row in &mut rows {
            if let Some(Item::Entry(at)) = row.item {
                let options = picker.listing.choices(at).to_vec();
                if let [Choice {
                    does: Ok(Does::Prompt(Asking::Key(action, table))),
                    ..
                }] = options.as_slice()
                {
                    row.right = self.keys_of(*table, *action);
                }
                choices.push(options);
            }
        }
        picker.listing.fill(rows, choices);
        self.focus.open(Over::Picker(picker));
    }

    /// Validate and durably store a shortcut before changing the live keymap.
    pub(super) fn bind(&mut self, action: Action, table: Table, chord: &str) {
        let rules = KeyRules::Always(action.name().to_owned());
        let parsed = Key::parse_chord(chord);
        if let Some((scope, bound)) = parsed
            .as_ref()
            .and_then(|keys| self.keymap.conflict(table, keys, action))
        {
            let why = shortcuts::overlaps(bound.label(), scope);
            self.ask_again(Asking::Key(action, table), chord, &why);
            return;
        }
        // Equivalent spellings share one literal configuration key.
        let as_written = parsed.map(|keys| {
            let written: Vec<String> = keys.into_iter().map(Key::written).collect();
            written.join(" ")
        });
        let chord = as_written.as_deref().unwrap_or(chord);
        let setting = format!("tui.keys.{}.\"{chord}\"", table.name());
        let mut proposed = self.keymap.clone();
        match proposed.bind(table, chord, &rules, true) {
            Ok(()) => {
                if let Err(error) = rekindle_utils::config_layers::save_key_binding(
                    self.config_path.as_deref(),
                    table.name(),
                    chord,
                    action.name(),
                ) {
                    self.ask_again(Asking::Key(action, table), chord, &words::not_kept(error));
                    return;
                }
                self.keymap = proposed;
                self.config
                    .keys
                    .entry(table.name().to_owned())
                    .or_default()
                    .insert(chord.to_owned(), rules);
                self.say(Level::Done, shortcuts::SAVED);
            }
            Err(problem) => {
                let error = KeymapError { setting, problem };
                self.ask_again(Asking::Key(action, table), chord, &error.to_string());
            }
        }
    }
}
