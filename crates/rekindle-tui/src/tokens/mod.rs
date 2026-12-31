//! Appearance: every colour, mark and state the client draws, resolved for
//! one terminal. Drawing code asks a [`Theme`] for a [`Token`], a pair of
//! them, a [`State`] or a [`Glyph`], and writes no colour or mark itself.

mod depth;
mod derive;
pub mod floors;
mod glyph;
mod load;
mod token;

use std::fmt::Write as _;

use ratatui::style::{Modifier, Style};

pub use depth::Depth;
pub use floors::Floor;
pub use glyph::{Glyph, Glyphs};
pub use load::{names, SHIPPED};
/// How panels are told apart. Declared with the config that chooses it.
pub use rekindle_types::config::user::Chrome;
pub use token::Token;

use token::Colours;

/// Why a theme was refused.
#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error("there is no theme {name:?}; the themes are {shipped}, or a path to a theme file")]
    NotFound { name: String, shipped: String },
    #[error(transparent)]
    File(#[from] opaline::OpalineError),
    #[error("the theme does not state {}", .0.join(", "))]
    Missing(Vec<&'static str>),
    #[error("the theme states {}, which no theme states", .0.join(", "))]
    Unknown(Vec<String>),
    #[error(
        "{} on {} is {ratio:.2}:1, and {} asks {:.2}:1",
        text.name(),
        on.name(),
        floor.held(),
        floor.ratio()
    )]
    Contrast {
        text: Token,
        on: Token,
        ratio: f32,
        floor: Floor,
    },
    #[error("{} and {} are one hue, and they answer two questions", a.name(), b.name())]
    SameHue { a: Token, b: Token },
}

/// What a thing is doing, beyond what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    Rest,
    /// It has the keyboard.
    Focused,
    /// The cursor is on it.
    Selected,
    /// It is shown and cannot be used now.
    Disabled,
}

/// One theme, solved and checked, for one terminal.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    name: String,
    /// What its author calls it; its name when nobody said.
    title: String,
    light: bool,
    /// What the theme states, to solve it again on another ground.
    stated: derive::Stated,
    held: load::HeldTo,
    /// Each floor the theme misses, in words. Empty for a theme of ours.
    missed: Vec<String>,
    colours: Colours,
    depth: Depth,
    glyphs: Glyphs,
    chrome: Chrome,
}

impl Theme {
    /// How panels are told apart.
    pub const fn chrome(&self) -> Chrome {
        self.chrome
    }

    /// This theme with panels told apart as `chrome` does.
    #[must_use]
    pub fn with_chrome(self, chrome: Chrome) -> Self {
        Self { chrome, ..self }
    }

    /// The theme `name`: one of [`names`], or the theme file at that path.
    ///
    /// # Errors
    /// There is no such theme, its file does not parse, or it is written in
    /// our vocabulary and is under a floor. A theme in opaline's vocabulary
    /// is never refused for a floor: see [`Theme::missed`].
    pub fn load(name: &str, depth: Depth, glyphs: Glyphs) -> Result<Self, ThemeError> {
        let found = load::named(name)?;
        let solved = Self::solved(name, found.light, &found.stated, found.held, depth, glyphs)?;
        Ok(Self {
            title: found.title,
            ..solved
        })
    }

    /// What the theme's author calls it.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Each floor this theme misses, as a sentence: what its author's
    /// colours do not meet, said wherever the theme is offered.
    pub fn missed(&self) -> &[String] {
        &self.missed
    }

    /// A theme from colours given by role, as the Host serves a skin:
    /// `(role, [r, g, b])` for every stated token and no other.
    /// Desktop roles are adapted to the terminal's derived surfaces before
    /// checking every floor. Theme files retain their authored colours.
    pub fn from_roles<'a>(
        name: &str,
        light: bool,
        roles: impl IntoIterator<Item = (&'a str, [u8; 3])>,
        depth: Depth,
        glyphs: Glyphs,
    ) -> Result<Self, ThemeError> {
        let stated = derive::legible(&load::from_roles(roles)?);
        let solved = Self::solved(name, light, &stated, load::HeldTo::Strictly, depth, glyphs)?;
        Ok(Self {
            title: load::DESKTOP_TITLE.to_owned(),
            ..solved
        })
    }

    /// The least a terminal can be: no colour, plain marks. What the tests
    /// draw on, so every state is proved to survive it.
    pub fn narrowest() -> Result<Self, ThemeError> {
        Self::load(load::DEFAULT_THEME, Depth::NoColour, Glyphs::ASCII)
    }

    fn solved(
        name: &str,
        light: bool,
        stated: &derive::Stated,
        held: load::HeldTo,
        depth: Depth,
        glyphs: Glyphs,
    ) -> Result<Self, ThemeError> {
        let colours = derive::solve(stated);
        let missed = match held {
            load::HeldTo::Strictly => {
                floors::check(&colours)?;
                Vec::new()
            }
            load::HeldTo::AsMade => floors::shortfalls(&colours)
                .iter()
                .map(ToString::to_string)
                .collect(),
        };
        Ok(Self {
            name: name.to_owned(),
            title: name.to_owned(),
            light,
            stated: *stated,
            held,
            missed,
            colours,
            depth,
            glyphs,
            chrome: Chrome::default(),
        })
    }

    /// This theme on the terminal's own `text` and `ground` colours. A
    /// theme that leaves its ground or its text to the terminal is solved
    /// again from what the terminal really shows; one that states both is
    /// returned as it is.
    ///
    /// # Errors
    /// The terminal's colours leave a pair under its floor: its text does
    /// not read on its own ground.
    pub fn on_terminal(&self, text: [u8; 3], ground: [u8; 3]) -> Result<Self, ThemeError> {
        let Some(stated) = derive::on_terminal(&self.stated, text, ground) else {
            return Ok(self.clone());
        };
        let light = stated.ground.luminance() > stated.body.luminance();
        let solved = Self::solved(
            &self.name,
            light,
            &stated,
            self.held,
            self.depth,
            self.glyphs,
        )?;
        Ok(Self {
            title: self.title.clone(),
            chrome: self.chrome,
            ..solved
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub const fn is_light(&self) -> bool {
        self.light
    }

    pub const fn depth(&self) -> Depth {
        self.depth
    }

    /// Text in `token`, on whatever is under it.
    pub fn text(&self, token: Token) -> Style {
        let mut style = Style::new();
        style.fg = self.depth.colour(self.colours.of(token));
        style
    }

    /// The ground `token`, under whatever is drawn on it.
    pub fn fill(&self, token: Token) -> Style {
        let mut style = Style::new();
        style.bg = self.depth.colour(self.colours.of(token));
        style
    }

    /// Text in `text` on the ground `on`.
    pub fn on(&self, text: Token, on: Token) -> Style {
        self.text(text).patch(self.fill(on))
    }

    /// The colour of `token` as red, green and blue: what a picture that
    /// is not opaque is shown over.
    pub fn rgb(&self, token: Token) -> [u8; 3] {
        let colour = self.colours.of(token);
        [colour.r, colour.g, colour.b]
    }

    /// Whether this terminal can show a picture: it has the half cell and
    /// more colours than its own sixteen, which belong to the person.
    pub fn shows_pictures(&self) -> bool {
        self.glyphs.is_unicode() && self.depth >= Depth::Ansi256
    }

    /// One cell of a picture: `upper` over `lower`, drawn as
    /// [`Glyph::UpperHalf`]. The colours are the picture's own, reduced to
    /// what this terminal shows.
    pub fn pixels(&self, upper: [u8; 3], lower: [u8; 3]) -> Style {
        let colour = |[red, green, blue]: [u8; 3]| {
            self.depth
                .colour(opaline::OpalineColor::new(red, green, blue))
        };
        let mut style = Style::new();
        (style.fg, style.bg) = (colour(upper), colour(lower));
        style
    }

    /// A QR image has fixed polarity, independent of the interface's light or dark theme.
    pub fn qr(&self) -> Style {
        if self.depth == Depth::NoColour {
            let style = Style::default();
            if self.is_light() {
                style.add_modifier(Modifier::REVERSED)
            } else {
                style
            }
        } else {
            self.pixels([255, 255, 255], [0, 0, 0])
        }
    }

    /// What `state` adds to a style. Every state is carried by weight or
    /// reverse as well as by colour, so it shows at every depth.
    pub fn state(&self, state: State) -> Style {
        let (style, modifiers) = match state {
            State::Rest => (Style::new(), Modifier::empty()),
            State::Focused => (self.text(Token::Accent), Modifier::BOLD),
            State::Selected if self.depth.shows_fills() => {
                (self.fill(Token::CursorRow), Modifier::BOLD)
            }
            State::Selected => (Style::new(), Modifier::BOLD.union(Modifier::REVERSED)),
            State::Disabled => (self.text(Token::Faint), Modifier::DIM),
        };
        style.add_modifier(self.depth.modifiers(modifiers))
    }

    /// `modifiers` as this terminal shows them, for weight that is meaning:
    /// a heading, a sender's name.
    pub fn weight(&self, modifiers: Modifier) -> Style {
        Style::new().add_modifier(self.depth.modifiers(modifiers))
    }

    pub const fn glyph(&self, glyph: Glyph) -> &'static str {
        self.glyphs.of(glyph)
    }

    pub const fn glyphs(&self) -> Glyphs {
        self.glyphs
    }

    /// The contrast of `text` on `on`, for the doctor page.
    pub fn contrast(&self, text: Token, on: Token) -> f32 {
        self.colours.of(text).contrast_ratio(self.colours.of(on))
    }

    /// Every token as a CSS custom property, for a host that draws with a
    /// stylesheet.
    pub fn css(&self) -> String {
        let mut css = String::from(":root {\n");
        for token in Token::ALL {
            let _ = writeln!(
                css,
                "  --rekindle-{}: {};",
                token.name(),
                self.colours.of(*token).to_hex()
            );
        }
        css.push_str("}\n");
        css
    }
}

#[cfg(test)]
#[path = "tokens_tests.rs"]
mod tests;
