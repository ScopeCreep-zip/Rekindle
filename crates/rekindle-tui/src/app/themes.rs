//! How the client looks and moves. A look is tried on while the cursor is on
//! it, over everything there is; choosing it stores it, and leaving without
//! choosing puts back what was worn before. The theme, how panels are told
//! apart and motion are all this one thing.

use rekindle_types::config::user::DESKTOP_THEME;
use rekindle_types::dto::skin::SkinBase;
use rekindle_types::dto::skin_library::SkinApplied;

use super::App;
use crate::motion::Motions;
use crate::overlay::page::Page;
use crate::overlay::picker::{Choice, Does, Look, Picker};
use crate::overlay::toast::Level;
use crate::overlay::Over;
use crate::pane::list::{Item, Row};
use crate::tokens::{names, Glyph, Theme, ThemeError};
use crate::words::asking as words;

/// Everything about how the client looks that can be tried on.
#[derive(Debug, Clone)]
struct Worn {
    /// It carries how panels are told apart.
    theme: Theme,
    animations: bool,
}

/// A look tried on.
#[derive(Debug)]
pub(super) struct Trying {
    /// What is put back when nothing is chosen.
    kept: Worn,
    /// The one drawn now. `None` to put it on again over another `kept`.
    shown: Option<Look>,
}

impl App {
    pub fn config_path(&mut self, path: Option<std::path::PathBuf>) {
        self.config_path = path;
    }

    /// The terminal's own colours are `text` on `ground` now. A theme that
    /// leaves its ground to the terminal is solved again for them; one
    /// that cannot read on them is kept as it was, and why is said.
    pub fn follow_terminal(&mut self, text: [u8; 3], ground: [u8; 3]) {
        self.terminal_colours = Some((text, ground));
        let kept = self
            .trying
            .as_ref()
            .map_or(&self.theme, |trying| &trying.kept.theme);
        match kept.on_terminal(text, ground) {
            Ok(theme) => self.keep_theme(theme),
            Err(refused) => self.say(
                Level::Warning,
                &format!("{}: {refused}", words::COLOURS_NOT_FOLLOWED),
            ),
        }
        self.frames.soon();
    }

    /// Take the skin the Host resolved: its colours by role, on its base, for
    /// this terminal. It is worn where the theme chosen is the desktop's, and
    /// offered by that name otherwise. One that states the wrong roles or
    /// breaks a contrast floor is refused, what is worn is kept, and whoever
    /// follows the desktop is told why.
    pub(super) fn apply_skin(&mut self, skin: &SkinApplied) {
        let light = match skin.base {
            SkinBase::Light => true,
            SkinBase::Dark => false,
        };
        let roles = skin
            .palette
            .iter()
            .map(|colour| (colour.role.as_str(), colour.rgb));
        let (depth, glyphs) = (self.theme.depth(), self.theme.glyphs());
        let follows = self.config.theme == DESKTOP_THEME;
        match Theme::from_roles(DESKTOP_THEME, light, roles, depth, glyphs) {
            Ok(theme) => {
                self.skin = Some(theme.clone());
                if follows {
                    self.keep_theme(theme.with_chrome(self.config.chrome));
                } else if let Some(trying) = &mut self.trying {
                    // The desktop's may be the one tried on.
                    trying.shown = None;
                }
            }
            Err(refused) if follows => self.say(
                Level::Warning,
                &format!("{}: {refused}", crate::words::fault::SKIN_NOT_APPLIED),
            ),
            Err(_) => {}
        }
    }

    /// Wear `theme` from now on. While another look is tried on, that one
    /// stays on screen and this one is what is gone back to.
    pub(super) fn keep_theme(&mut self, theme: Theme) {
        match &mut self.trying {
            Some(trying) => {
                trying.kept.theme = theme;
                trying.shown = None;
            }
            None => self.theme = theme,
        }
    }

    /// Offer every theme, the one worn marked. A theme from elsewhere is
    /// offered in its author's colours, with each floor they miss said
    /// under it; one that cannot be loaded is listed with why.
    pub(super) fn pick_theme(&mut self) {
        let (mut rows, mut choices) = (Vec::new(), Vec::new());
        for (at, name) in names().into_iter().enumerate() {
            let look = Look::Theme(name.to_owned());
            let loaded = self.load_theme(name);
            rows.push(match &loaded {
                Ok(theme) => Row {
                    mark: Some(self.mark(&look)),
                    right: words::polarity(theme.is_light()).to_owned(),
                    detail: words::theme_misses(theme.missed()),
                    ..Row::new(Item::Entry(at), theme.title())
                },
                Err(refused) => Row {
                    dim: true,
                    detail: Some(refused.to_string()),
                    ..Row::new(Item::Entry(at), name)
                },
            });
            let does = loaded
                .map(|_| Does::Look(look))
                .map_err(|refused| refused.to_string());
            choices.push(vec![Choice::new(name, does)]);
        }
        self.offer_looks(words::THEMES, rows, choices);
    }

    /// Offer `choices` between looks, the one worn marked.
    pub(super) fn pick_look(&mut self, title: &str, choices: Vec<Choice>) {
        let rows = choices
            .iter()
            .enumerate()
            .map(|(at, choice)| Row {
                mark: match &choice.does {
                    Ok(Does::Look(look)) => Some(self.mark(look)),
                    _ => None,
                },
                ..Row::new(Item::Entry(at), choice.label.as_str())
            })
            .collect();
        let choices = choices.into_iter().map(|choice| vec![choice]).collect();
        self.offer_looks(title, rows, choices);
    }

    /// The cursor begins on what is worn, so that opening a chooser changes
    /// nothing.
    fn offer_looks(&mut self, title: &str, rows: Vec<Row>, choices: Vec<Vec<Choice>>) {
        let mut picker = Picker::new(&words::tried_on(title), Vec::new(), self.notify());
        picker.listing.fill(rows, choices);
        let worn = picker
            .listing
            .item_for(|does| matches!(does, Does::Look(look) if self.wears(look)));
        if let Some(item) = worn {
            picker.listing.focus_named(&item.key());
        }
        let saved = picker
            .listing
            .chosen_row()
            .map_or_else(|| self.theme.title().to_owned(), |row| row.text.clone());
        picker.preview(saved);
        self.focus.open(Over::Picker(Box::new(picker)));
    }

    fn mark(&self, look: &Look) -> Glyph {
        if self.wears(look) {
            Glyph::Selected
        } else {
            Glyph::Unselected
        }
    }

    /// Whether `look` is part of how the client looks when none is tried on.
    pub(super) fn wears(&self, look: &Look) -> bool {
        let (theme, animations) = match &self.trying {
            Some(trying) => (&trying.kept.theme, trying.kept.animations),
            None => (&self.theme, self.config.animations),
        };
        match look {
            Look::Theme(name) => name == theme.name(),
            Look::Chrome(chrome) => *chrome == theme.chrome(),
            Look::Animations(enabled) => *enabled == animations,
        }
    }

    fn load_theme(&self, name: &str) -> Result<Theme, ThemeError> {
        if let Some(skin) = self.skin.as_ref().filter(|skin| skin.name() == name) {
            return Ok(skin.clone());
        }
        let (depth, glyphs) = (self.theme.depth(), self.theme.glyphs());
        let theme = Theme::load(name, depth, glyphs)?;
        match self.terminal_colours {
            Some((text, ground)) => theme.on_terminal(text, ground),
            None => Ok(theme),
        }
    }

    /// `worn` with `look` in place of what it says of the same.
    fn with(&self, worn: &Worn, look: &Look) -> Result<Worn, ThemeError> {
        let mut worn = worn.clone();
        match look {
            Look::Theme(name) => {
                worn.theme = self.load_theme(name)?.with_chrome(worn.theme.chrome());
            }
            Look::Chrome(chrome) => worn.theme = worn.theme.with_chrome(*chrome),
            Look::Animations(enabled) => worn.animations = *enabled,
        }
        Ok(worn)
    }

    fn worn(&self) -> Worn {
        Worn {
            theme: self.theme.clone(),
            animations: self.config.animations,
        }
    }

    fn wear(&mut self, worn: Worn) {
        self.theme = worn.theme;
        if self.config.animations != worn.animations {
            self.config.animations = worn.animations;
            self.motions = Motions::new(!worn.animations);
            self.sheet.motion(!worn.animations);
        }
        self.frames.soon();
    }

    /// The look the cursor is on, when the keys are in a chooser of looks.
    fn look_chosen(&mut self) -> Option<Look> {
        if self.focus.overlays().next().is_none() && self.focus.chord().is_none() {
            return match self.destination_mut()?.view.inline_choice() {
                Some(Does::Look(look)) => Some(look.clone()),
                _ => None,
            };
        }
        let Some(Over::Picker(picker)) = self.focus.top() else {
            return None;
        };
        match picker.listing.chosen_does() {
            Some(Does::Look(look)) => Some(look.clone()),
            _ => None,
        }
    }

    /// Put on what the cursor is on before anything is drawn, or put back
    /// what was worn once it is on no look: the chooser was left, another
    /// tab was gone to, or nothing matches what is typed.
    pub(super) fn try_look(&mut self) {
        let Some(look) = self.look_chosen() else {
            if let Some(trying) = self.trying.take() {
                self.wear(trying.kept);
                self.refresh_pages(|page| *page == Page::Settings);
            }
            return;
        };
        if self
            .trying
            .as_ref()
            .is_some_and(|trying| trying.shown.as_ref() == Some(&look))
        {
            return;
        }
        let kept = self
            .trying
            .take()
            .map_or_else(|| self.worn(), |trying| trying.kept);
        // Terminal colours can change after the choices were loaded. An invalid
        // proposal stays selected, but cannot leave a stale preview on screen.
        match self.with(&kept, &look) {
            Ok(worn) => self.wear(worn),
            Err(refused) => {
                self.wear(kept.clone());
                self.say(Level::Warning, &refused.to_string());
            }
        }
        self.trying = Some(Trying {
            kept,
            shown: Some(look),
        });
    }

    /// Store `look` and wear it from now on. When it cannot be stored that
    /// is said, and its chooser stays open with the cursor on it.
    pub(super) fn keep_look(&mut self, look: &Look) {
        let kept = self
            .trying
            .as_ref()
            .map_or_else(|| self.worn(), |trying| trying.kept.clone());
        let worn = match self.with(&kept, look) {
            Ok(worn) => worn,
            Err(refused) => return self.say(Level::Warning, &refused.to_string()),
        };
        let path = self.config_path.as_deref();
        let stored = match look {
            Look::Theme(name) => {
                rekindle_utils::config_layers::save_string(path, "tui", "theme", name)
            }
            Look::Chrome(chrome) => {
                rekindle_utils::config_layers::save_string(path, "tui", "chrome", chrome.name())
            }
            Look::Animations(enabled) => {
                rekindle_utils::config_layers::save_bool(path, "tui", "animations", *enabled)
            }
        };
        if let Err(error) = stored {
            self.say(Level::Warning, &words::not_kept(&error));
            return;
        }
        if matches!(self.focus.top(), Some(Over::Picker(_))) && self.look_chosen().is_some() {
            self.focus.close();
        }
        if let Some(destination) = self.destination_mut() {
            destination.view.collapse();
        }
        self.trying = None;
        self.wear(worn);
        match look {
            Look::Theme(name) => self.config.theme.clone_from(name),
            Look::Chrome(chrome) => self.config.chrome = *chrome,
            // Worn and configured are one value for motion.
            Look::Animations(_) => {}
        }
        self.say(Level::Done, words::look_kept(look));
        self.refresh_pages(|page| *page == Page::Settings);
    }

    /// Tell panels apart the other way from now on.
    pub(super) fn switch_chrome(&mut self) {
        self.keep_look(&Look::Chrome(self.theme.chrome().other()));
    }
}

#[cfg(test)]
#[path = "themes_tests.rs"]
mod tests;
