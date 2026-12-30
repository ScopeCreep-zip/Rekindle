//! What every theme holds, whoever wrote it. The loader and the tests run
//! the one [`check`].

use opaline::OpalineColor;

use super::token::{Colours, Token};
use super::ThemeError;

/// WCAG 2.1 1.4.3: text against every fill it can land on.
pub const TEXT_FLOOR: f32 = 4.5;
/// WCAG 2.1 1.4.11: a line against what it is drawn on.
pub const LINE: f32 = 3.0;
/// Two texts closer than this are read as the same text.
pub const MUTED_STEP: f32 = 1.15;
/// The smallest change of a fill that is seen as a change.
pub const VISIBLE_STEP: f32 = 1.05;
/// A well is off the ground by at least this,
pub const WELL_MIN: f32 = 1.10;
/// and by no more than this, past which it is a second page.
pub const WELL_MAX: f32 = 1.35;
/// Two hues closer than this many degrees are one hue.
pub const HUES_APART: f32 = 30.0;

/// Which floor a pair is held to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Floor {
    Text,
    Line,
    MutedStep,
    VisibleStep,
    WellMin,
    WellMax,
}

impl Floor {
    /// What is held to this floor, as a refusal or an exception names it.
    pub const fn held(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Line => "a line",
            Self::MutedStep => "a second text",
            Self::VisibleStep => "a step between fills",
            Self::WellMin => "a well",
            Self::WellMax => "a well, at most,",
        }
    }

    pub const fn ratio(self) -> f32 {
        match self {
            Self::Text => TEXT_FLOOR,
            Self::Line => LINE,
            Self::MutedStep => MUTED_STEP,
            Self::VisibleStep => VISIBLE_STEP,
            Self::WellMin => WELL_MIN,
            Self::WellMax => WELL_MAX,
        }
    }
}

/// Hue in degrees, `None` for a grey.
fn hue(colour: OpalineColor) -> Option<f32> {
    let (r, g, b) = (
        f32::from(colour.r),
        f32::from(colour.g),
        f32::from(colour.b),
    );
    let max = r.max(g).max(b);
    let chroma = max - r.min(g).min(b);
    if chroma < 1.0 {
        return None;
    }
    let turn = if (max - r).abs() < f32::EPSILON {
        (g - b) / chroma
    } else if (max - g).abs() < f32::EPSILON {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    };
    Some((turn * 60.0).rem_euclid(360.0))
}

/// How far apart the hues of two colours are, in degrees. A grey is as far
/// from any hue as a hue can be, and no way from another grey.
pub(super) fn apart(a: OpalineColor, b: OpalineColor) -> f32 {
    match (hue(a), hue(b)) {
        (Some(a), Some(b)) => {
            let turn = (a - b).abs();
            turn.min(360.0 - turn)
        }
        (None, Some(_)) | (Some(_), None) => 180.0,
        (None, None) => 0.0,
    }
}

fn at_least(colours: &Colours, text: Token, on: Token, floor: Floor) -> Result<(), ThemeError> {
    let ratio = colours.of(text).contrast_ratio(colours.of(on));
    if ratio >= floor.ratio() {
        return Ok(());
    }
    Err(ThemeError::Contrast {
        text,
        on,
        ratio,
        floor,
    })
}

/// Every invariant of a theme's colours; the first one broken is the error.
pub(super) fn check(colours: &Colours) -> Result<(), ThemeError> {
    shortfalls(colours).into_iter().next().map_or(Ok(()), Err)
}

/// Every invariant `colours` break, in the order they are checked. A theme
/// of ours is refused for the first; a theme written elsewhere is shown as
/// its author made it, and says each.
pub(super) fn shortfalls(colours: &Colours) -> Vec<ThemeError> {
    let mut pairs: Vec<(Token, Token, Floor)> = Vec::new();
    for text in Token::TEXTS {
        for on in Token::FILLS {
            pairs.push((*text, *on, Floor::Text));
        }
    }
    for line in Token::LINES {
        for on in [Token::Ground, Token::Raised] {
            pairs.push((*line, on, Floor::Line));
        }
    }
    pairs.extend([
        (Token::Raised, Token::Ground, Floor::VisibleStep),
        (Token::Well, Token::Raised, Floor::VisibleStep),
        (Token::CursorRow, Token::Well, Floor::VisibleStep),
        (Token::Well, Token::Ground, Floor::WellMin),
    ]);
    let mut broken: Vec<ThemeError> = pairs
        .into_iter()
        .filter_map(|(text, on, floor)| at_least(colours, text, on, floor).err())
        .collect();
    let well = colours.well.contrast_ratio(colours.ground);
    if well > WELL_MAX {
        broken.push(ThemeError::Contrast {
            text: Token::Well,
            on: Token::Ground,
            ratio: well,
            floor: Floor::WellMax,
        });
    }
    broken.extend(at_least(colours, Token::Muted, Token::Body, Floor::MutedStep).err());
    // Where you are and what wants you are two questions, so two hues.
    if apart(colours.accent, colours.attention) < HUES_APART {
        broken.push(ThemeError::SameHue {
            a: Token::Accent,
            b: Token::Attention,
        });
    }
    broken
}
