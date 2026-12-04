//! The pack's link colour (roles slice 2 item 2): a link reads apart from
//! the body text around it (WCAG 1.4.1; G183 asks 3:1 between them where a
//! link has no other cue) and keeps the pack's own hue.
//!
//! A pack that names a link keeps it ([`super::pack_roles::derive`]): the
//! pack's own colour wins, even where it authored its link in its text
//! colour (StealthX's `MainTextColor`). One
//! that does not takes the first of its own chromatic colours
//! ([`LINK_CANDIDATES`]: its accent text, then the text it draws elsewhere) that
//! stands apart from its body text (D2's
//! distance, [`MIN_DISTANCE`]): XGlow's light `#d1f0f6` selected text is
//! nearly its white body text, so its link takes its cyan `#74e2f8` status
//! text. A pack with no such colour (Alloy's greys, Simple X's white on
//! black, Combat's one green) takes its body text moved in lightness toward
//! its ground, at its own hue, as far as it still reads 4.5:1 there: the
//! link farthest from the text that stays readable. Before this, those
//! three served a link equal to their body text.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::TokenValue;

use crate::access::science::{distance, Vision};
use crate::access::MIN_DISTANCE;
use crate::colour;
use crate::lightness;

/// Where a pack's own link hue is looked for, in order.
pub const LINK_CANDIDATES: [&str; 5] = [
    "accent.text",
    "text.status",
    "text.secondary",
    "text.clan",
    "accent.fill",
];

/// WCAG 1.4.3, as a ratio.
const TEXT_FLOOR: f64 = 4.5;

/// The link of a pack whose seeds are `ground` and body `text`, read from
/// `tokens` (see the module doc). `hued` says whether a candidate has a
/// hue of its own.
pub fn derive(
    tokens: &BTreeMap<String, TokenValue>,
    ground: [u8; 3],
    text: [u8; 3],
    hued: impl Fn([u8; 3]) -> bool,
) -> [u8; 3] {
    let rgb = |id: &str| match tokens.get(id) {
        Some(TokenValue::Color { r, g, b, .. }) => Some([*r, *g, *b]),
        _ => None,
    };
    LINK_CANDIDATES
        .iter()
        .filter_map(|id| rgb(id))
        .find(|c| hued(*c) && apart(*c, text))
        .unwrap_or_else(|| toward_ground(text, ground))
}

/// Whether `link` reads apart from the body `text` (D2's distance).
#[must_use]
pub fn apart(link: [u8; 3], text: [u8; 3]) -> bool {
    distance(link, text, Vision::Normal) >= MIN_DISTANCE
}

/// The role a walk must keep `id` apart from (D2's distance): the link and
/// the body text.
#[must_use]
pub fn partner(id: &str) -> Option<&'static str> {
    match id {
        "link" => Some("text.base"),
        "text.base" => Some("link"),
        _ => None,
    }
}

/// Whether a walk's step of the link or the body text from `original` to
/// `new` keeps it apart from `other`, its [`partner`]'s colour: a step may
/// not bring the two within D2's distance (roles slice 2 item 6), though a
/// pair the pack authored that close (StealthX links in its text colour)
/// may move without closing further. The walk moves the ground or the other
/// role instead.
#[must_use]
pub fn step_keeps_apart(original: [u8; 3], new: [u8; 3], other: [u8; 3]) -> bool {
    let after = distance(new, other, Vision::Normal);
    after >= MIN_DISTANCE || after >= distance(original, other, Vision::Normal)
}

/// The farthest Oklab lightness a walk of the link or the body text from
/// `original` (towards white when `up`) may reach and still keep apart
/// from `other` ([`step_keeps_apart`]), its chroma gamut-mapped at its hue;
/// `None` when the whole way to black or white keeps apart. The walks end
/// there, as a semantic role's walk ends at its band
/// (`access::semantic::bound`), because the distance is not monotonic in
/// lightness and a walk first tries its end.
#[must_use]
pub fn apart_end(original: [u8; 3], other: [u8; 3], up: bool) -> Option<f64> {
    let [l, a, b] = lightness::oklab(original);
    let at = |x: f64| lightness::mapped([x, a, b]);
    let end = if up { 1.0 } else { 0.0 };
    if step_keeps_apart(original, at(end), other) {
        return None;
    }
    let (mut lo, mut hi) = (l, end);
    for _ in 0..24 {
        let mid = f64::midpoint(lo, hi);
        if step_keeps_apart(original, at(mid), other) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo)
}

/// `text` moved in Oklab lightness toward `ground`, its a and b kept, as
/// far as it still reads [`TEXT_FLOOR`] on `ground`; `text` when it does
/// not read there at all.
#[must_use]
pub fn toward_ground(text: [u8; 3], ground: [u8; 3]) -> [u8; 3] {
    if colour::contrast(text, ground) < TEXT_FLOOR {
        return text;
    }
    let [l, a, b] = lightness::oklab(text);
    let end = lightness::oklab(ground)[0];
    let at = |t: f64| lightness::from_oklab([l + (end - l) * t, a, b]);
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for _ in 0..lightness::STEPS {
        let mid = f64::midpoint(lo, hi);
        if colour::contrast(at(mid), ground) >= TEXT_FLOOR {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(lo)
}

#[cfg(test)]
#[path = "pack_link_tests.rs"]
mod tests;
