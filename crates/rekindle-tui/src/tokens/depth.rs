//! How many colours leave for the terminal. Decided once, carried as a
//! value, applied where a style is made: no widget sees it.

use opaline::{ColorDepth, OpalineColor, TerminalColor};
use ratatui::style::{Color, Modifier};

/// What the output can show, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Depth {
    /// Not a terminal: no colour and no weight either.
    NoTty,
    /// No colour; weight, underline and reverse still show.
    NoColour,
    /// The sixteen colours of the person's scheme, chosen by hue.
    Ansi16,
    /// The 256-colour palette, without the scheme's sixteen.
    Ansi256,
    TrueColour,
}

/// The sixteen scheme colours by their number.
const SIXTEEN: [Color; 16] = [
    Color::Black,
    Color::Red,
    Color::Green,
    Color::Yellow,
    Color::Blue,
    Color::Magenta,
    Color::Cyan,
    Color::Gray,
    Color::DarkGray,
    Color::LightRed,
    Color::LightGreen,
    Color::LightYellow,
    Color::LightBlue,
    Color::LightMagenta,
    Color::LightCyan,
    Color::White,
];

impl Depth {
    /// From the environment's own words, for an output that is a terminal
    /// or is not.
    pub fn from_env(var: impl Fn(&str) -> Option<String>, terminal: bool) -> Self {
        if !terminal {
            return Self::NoTty;
        }
        match ColorDepth::from_env(var) {
            ColorDepth::TrueColor => Self::TrueColour,
            ColorDepth::Ansi256 => Self::Ansi256,
            ColorDepth::Ansi16 => Self::Ansi16,
            // The enum is the dependency's and may grow: a depth this does
            // not know shows no colour.
            _ => Self::NoColour,
        }
    }

    /// Whether a fill can be told from the ground by its colour alone.
    pub const fn shows_fills(self) -> bool {
        matches!(self, Self::Ansi256 | Self::TrueColour)
    }

    /// `colour` as this depth sends it; `None` where no colour is sent.
    pub(super) fn colour(self, colour: OpalineColor) -> Option<Color> {
        let depth = match self {
            Self::NoTty | Self::NoColour => return None,
            Self::Ansi16 => ColorDepth::Ansi16,
            Self::Ansi256 => ColorDepth::Ansi256,
            Self::TrueColour => ColorDepth::TrueColor,
        };
        Some(match colour.at_depth(depth) {
            TerminalColor::Default => Color::Reset,
            TerminalColor::Ansi(n) => SIXTEEN[usize::from(n % 16)],
            TerminalColor::Indexed(n) => Color::Indexed(n),
            TerminalColor::Rgb(r, g, b) => Color::Rgb(r, g, b),
        })
    }

    /// `modifiers` as this depth sends them.
    pub(super) const fn modifiers(self, modifiers: Modifier) -> Modifier {
        match self {
            Self::NoTty => Modifier::empty(),
            Self::NoColour | Self::Ansi16 | Self::Ansi256 | Self::TrueColour => modifiers,
        }
    }
}
