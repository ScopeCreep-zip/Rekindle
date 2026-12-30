//! The tokens a theme does not state, solved from the ones it does. Each
//! step is a contrast against the ground, taken toward the body colour, so
//! a dark theme lifts and a light theme lowers by the same rule.

use opaline::OpalineColor;

use super::floors;
use super::token::Colours;

/// The sidebar against the ground.
const RAISED: f32 = 1.08;
/// A well against the ground, inside the floor's window.
const WELL: f32 = 1.18;
/// The cursor's row against the ground.
pub(super) const CURSOR_ROW: f32 = 1.27;
/// How far faint text starts from muted toward the ground, before it is
/// brought back to the text floor.
const FAINT_TOWARD_GROUND: f32 = 0.25;
/// How far a value in code stands from the accent toward the body colour:
/// near enough to the body to read as code, far enough to be told from it.
const LITERAL_TOWARD_BODY: f32 = 0.5;

/// What a theme file states.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Stated {
    pub(super) ground: OpalineColor,
    pub(super) body: OpalineColor,
    pub(super) muted: OpalineColor,
    pub(super) accent: OpalineColor,
    pub(super) attention: OpalineColor,
    pub(super) own: OpalineColor,
    pub(super) error: OpalineColor,
    pub(super) warning: OpalineColor,
    pub(super) success: OpalineColor,
    pub(super) line: OpalineColor,
    pub(super) link: OpalineColor,
}

/// The nearest colour to `from` on the way to `toward` that reaches `ratio`
/// against `from`; `toward` itself when nothing on the way does.
pub(super) fn step(from: OpalineColor, toward: OpalineColor, ratio: f32) -> OpalineColor {
    let from = from.to_rgb();
    (0..=255u8)
        .map(|part| from.lerp(toward, f32::from(part) / 255.0))
        .find(|colour| colour.contrast_ratio(from) >= ratio)
        .unwrap_or_else(|| toward.to_rgb())
}

/// `stated` on the terminal's own `text` and `ground`, for a theme that
/// leaves either to the terminal. What it leaves stays left: it is painted
/// as the terminal's default, and its real colour is what the arithmetic
/// uses. Every other colour is moved just far enough to read on that
/// ground, so one theme is right on a light terminal and a dark one.
/// `None` when the theme leaves nothing to the terminal.
pub(super) fn on_terminal(stated: &Stated, text: [u8; 3], ground: [u8; 3]) -> Option<Stated> {
    let left = |stated: OpalineColor, real: [u8; 3]| {
        stated
            .is_terminal_default()
            .then(|| OpalineColor::terminal_default(OpalineColor::from(real)))
    };
    let (own_ground, own_body) = (left(stated.ground, ground), left(stated.body, text));
    if own_ground.is_none() && own_body.is_none() {
        return None;
    }
    Some(legible(&Stated {
        ground: own_ground.unwrap_or(stated.ground),
        body: own_body.unwrap_or(stated.body),
        ..*stated
    }))
}

/// `stated` with every colour but its ground and its body moved just far
/// enough to read on that ground: a colour chosen for another ground, or by
/// someone who did not write for these floors, keeps its hue and is seen.
pub(super) fn legible(stated: &Stated) -> Stated {
    let Stated { ground, body, .. } = *stated;
    // The fill furthest from the ground: text that reads there reads on all.
    let furthest = step(ground, body, CURSOR_ROW);
    let read = |colour: OpalineColor| colour.ensure_contrast(furthest, floors::TEXT_FLOOR);
    Stated {
        ground,
        body,
        muted: read(stated.muted),
        accent: read(stated.accent),
        attention: read(stated.attention),
        own: read(stated.own),
        error: read(stated.error),
        warning: read(stated.warning),
        success: read(stated.success),
        line: stated
            .line
            .ensure_contrast(step(ground, body, RAISED), floors::LINE),
        link: read(stated.link),
    }
}

/// Every token's colour for `stated`.
pub(super) fn solve(stated: &Stated) -> Colours {
    let Stated {
        ground,
        body,
        muted,
        accent,
        attention,
        own,
        error,
        warning,
        success,
        line,
        link,
    } = *stated;
    let raised = step(ground, body, RAISED);
    let well = step(ground, body, WELL);
    let cursor_row = step(ground, body, CURSOR_ROW);
    // The cursor's row is the fill furthest from the ground, so text that
    // reads there reads on every fill.
    let faint = muted
        .lerp(ground, FAINT_TOWARD_GROUND)
        .ensure_contrast(cursor_row, floors::TEXT_FLOOR);
    Colours {
        ground,
        raised,
        well,
        cursor_row,
        body,
        muted,
        faint,
        accent,
        attention,
        own,
        error,
        warning,
        success,
        line,
        ring: accent.ensure_contrast(raised, floors::LINE),
        code_ground: well,
        code_literal: accent
            .lerp(body, LITERAL_TOWARD_BODY)
            .ensure_contrast(cursor_row, floors::TEXT_FLOOR),
        quote_bar: line,
        link,
    }
}
