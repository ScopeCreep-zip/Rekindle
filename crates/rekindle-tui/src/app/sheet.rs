//! Shared sheet navigation and activation for keys, pointer and semantic targets.

use tokio::time::Instant;

use super::App;
use crate::input::action::Action;
use crate::input::key::Key;
use crate::input::keymap::{Resolved, Table};
use crate::input::mode::Chord;
use crate::overlay::sheet::Target;
use crate::overlay::toast::Level;

impl App {
    pub(super) fn sheet_open(&self) -> bool {
        self.focus.chord().is_some_and(Chord::is_menu)
    }

    /// Whether the sheet is on screen. For a moment after it is opened it is
    /// not, and what is on screen is what a press lands on.
    pub(super) fn sheet_shown(&self) -> bool {
        self.focus.chord().is_some_and(|chord| {
            chord.is_menu() && (self.sheet.revealed() || chord.shown_from() <= Instant::now())
        })
    }

    pub(super) fn sheet_key(&mut self, key: Key) -> bool {
        if !self.sheet_open() {
            return false;
        }
        let action = if key == Key::ESC {
            Action::Escape
        } else {
            let Resolved::Run(action) = self.keymap.resolve(Table::Menu, &[key], &self.snapshot())
            else {
                return false;
            };
            action
        };
        self.sheet_action(action)
    }

    pub(super) fn sheet_action(&mut self, action: Action) -> bool {
        if !self.sheet_open() {
            return false;
        }
        let state = self.snapshot();
        self.sheet.reveal();
        match action {
            Action::Next
            | Action::CharacterLeft
            | Action::CharacterRight
            | Action::Previous
            | Action::PageDown
            | Action::PageUp
            | Action::First
            | Action::Last => self.sheet.navigate(action, &state),
            Action::Escape | Action::Out => {
                if !self.sheet.back() {
                    self.focus.go_back(&state);
                }
            }
            Action::Accept => {
                if let Some(target) = self.sheet.selected(&state) {
                    self.sheet_activate(target);
                }
            }
            Action::Palette => self.search_sheet(),
            _ => return false,
        }
        true
    }

    pub(super) fn sheet_activate(&mut self, target: Target) {
        let state = self.snapshot();
        if !self.sheet.focus(target, &state) {
            return;
        }
        if let Target::Run(action) = target {
            if let Some(why) = action.refusal(&state) {
                self.say(Level::Info, why);
                return;
            }
        }
        let Some(target) = self.sheet.enter(target) else {
            return;
        };
        if target == Target::Run(Action::Palette) {
            self.search_sheet();
            return;
        }
        self.focus.go_back(&state);
        match target {
            Target::Run(action) => self.act(action),
            Target::Group(_) => {}
        }
    }
}
