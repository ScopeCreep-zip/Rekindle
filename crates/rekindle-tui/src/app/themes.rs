//! Choosing how the client looks: every theme that can be named, each with
//! whether it is light or dark and what its colours miss.

use super::App;
use crate::overlay::picker::{Choice, Does};
use crate::overlay::toast::Level;
use crate::pane::list::{Item, Row};
use crate::tokens::{names, Glyph, Theme};
use crate::words::asking as words;

impl App {
    /// Offer every theme, the one shown marked. A theme from elsewhere is
    /// offered in its author's colours, with each floor they miss said
    /// under it; one that cannot be loaded is listed with why.
    pub(super) fn pick_theme(&mut self) {
        let (depth, glyphs) = (self.theme.depth(), self.theme.glyphs());
        let (mut rows, mut choices) = (Vec::new(), Vec::new());
        for (at, name) in names().into_iter().enumerate() {
            let loaded = Theme::load(name, depth, glyphs);
            let row = match &loaded {
                Ok(theme) => {
                    let mark = if name == self.theme.name() {
                        Glyph::Selected
                    } else {
                        Glyph::Unselected
                    };
                    Row {
                        mark: Some(mark),
                        right: words::polarity(theme.is_light()).to_owned(),
                        detail: words::theme_misses(theme.missed()),
                        ..Row::new(Item::Entry(at), theme.title())
                    }
                }
                Err(refused) => Row {
                    dim: true,
                    detail: Some(refused.to_string()),
                    ..Row::new(Item::Entry(at), name)
                },
            };
            rows.push(row);
            let does = loaded
                .map(|_| Does::Theme(name.to_owned()))
                .map_err(|refused| refused.to_string());
            choices.push(vec![Choice::new(name, does)]);
        }
        self.pick_with(words::THEMES, rows, choices);
    }

    /// Show the theme `name` from now on, on the terminal's own colours
    /// when it leaves its ground to the terminal, and say how to keep it.
    pub(super) fn use_theme(&mut self, name: &str) {
        let (depth, glyphs) = (self.theme.depth(), self.theme.glyphs());
        match Theme::load(name, depth, glyphs) {
            Ok(theme) => {
                let theme = theme.with_chrome(self.theme.chrome());
                self.theme = match self.terminal_colours {
                    Some((text, ground)) => theme.on_terminal(text, ground).unwrap_or(theme),
                    None => theme,
                };
                self.say(Level::Done, &words::keep_theme(name));
            }
            Err(refused) => self.say(Level::Warning, &refused.to_string()),
        }
        self.frames.soon();
    }

    /// Tell panels apart the other way from now on, and say how to keep it.
    pub(super) fn switch_chrome(&mut self) {
        let chrome = self.theme.chrome().other();
        self.theme = self.theme.clone().with_chrome(chrome);
        self.say(Level::Done, &words::keep_chrome(chrome.name()));
        self.frames.soon();
    }
}

#[cfg(test)]
#[path = "themes_tests.rs"]
mod tests;
