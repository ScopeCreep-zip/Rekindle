//! Semantic hues keep their identity (roles slice 2 item 1): a role whose
//! colour carries meaning by its hue (danger red, success green) reads as
//! that hue on every skin, however the walks settle its contrast. The base
//! walk once drove Alloy's `danger.text` from `#b00019` to `#3f0000` and
//! its `success.text` to `#001a00`, and XGlow's `danger.text` to `#ffe1d4`:
//! each passed 4.5:1 but read as black or white, so the meaning WCAG 1.4.1
//! lets colour carry alongside the words was lost.
//!
//! A semantic colour reads as its hue ([`reads_as`]) when its OKLCH hue
//! lies in its sector, its chroma is at least [`MIN_CHROMA`] (above D1's
//! 0.06 floor, so it is a clear red or green, not a tinted grey) and its
//! Oklab lightness lies in [`LIGHTNESS`], where the sRGB gamut still holds
//! that chroma for both hues (a red at L 0.33 is `#6c0000`, chroma 0.14, a
//! green at L 0.305 `#003b00`, chroma 0.10; at L 0.23 the gamut leaves
//! `#3f0000`, which reads as black). Both walks
//! move a semantic role only inside that band ([`bound`], [`holds`]); a
//! pair its text cannot settle there moves its ground instead.

use super::science::{linear, oklch};
use super::DANGER_HUE;
use crate::lightness;

/// The OKLCH hue sector read as green (the registry's success colours sit
/// at 142°-150°).
pub const GREEN_HUE: (f64, f64) = (110.0, 170.0);
/// The least OKLCH chroma at which a semantic colour reads as its hue.
pub const MIN_CHROMA: f64 = 0.08;
/// The Oklab lightness band a semantic colour stays in.
pub const LIGHTNESS: (f64, f64) = (0.30, 0.90);

/// How far inside the band a walk ends.
const EDGE: f64 = 0.005;

/// The semantic roles and the hue sector each reads as.
pub const SEMANTIC_ROLES: [(&str, (f64, f64)); 5] = [
    ("danger.text", DANGER_HUE),
    ("danger.fill", DANGER_HUE),
    ("success.text", GREEN_HUE),
    ("success.fill", GREEN_HUE),
    ("status.online-text", GREEN_HUE),
];

/// The hue sector `id` reads as, when it is a semantic role.
#[must_use]
pub fn sector(id: &str) -> Option<(f64, f64)> {
    SEMANTIC_ROLES
        .iter()
        .find(|(r, _)| *r == id)
        .map(|(_, s)| *s)
}

/// Whether `rgb` reads as a hue of `sector` (see the module doc).
#[must_use]
pub fn reads_as(rgb: [u8; 3], sector: (f64, f64)) -> bool {
    let (chroma, hue) = oklch(linear(rgb));
    let l = lightness::oklab(rgb)[0];
    chroma >= MIN_CHROMA
        && (sector.0..=sector.1).contains(&hue)
        && (LIGHTNESS.0..=LIGHTNESS.1).contains(&l)
}

/// Whether `rgb` may be `id`'s colour after a walk moves it: any colour
/// for a role that is not semantic, else one that reads as its hue.
#[must_use]
pub fn holds(id: &str, rgb: [u8; 3]) -> bool {
    sector(id).is_none_or(|s| reads_as(rgb, s))
}

/// Where a walk of a role may take its lightness ([`bound`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HueBound {
    /// Not a semantic role: the walk runs to black or white.
    Free,
    /// A semantic role: the walk ends at this lightness, where it last
    /// reads as its hue.
    To(f64),
    /// A semantic role already at or past that end: no move that way holds.
    Stuck,
}

/// Where a walk of `id` from `original` (towards white when `up`) may go
/// (see [`HueBound`]).
#[must_use]
pub fn bound(id: &str, original: [u8; 3], up: bool) -> HueBound {
    let Some(sector) = sector(id) else {
        return HueBound::Free;
    };
    let [l, a, b] = lightness::oklab(original);
    // A hair inside the band, so the 8-bit colour at the end still lies in it.
    let edge = if up {
        LIGHTNESS.1 - EDGE
    } else {
        LIGHTNESS.0 + EDGE
    };
    if (up && l >= edge) || (!up && l <= edge) {
        return HueBound::Stuck;
    }
    // The gamut narrows toward black and white: the walk ends where the
    // gamut-mapped colour at this hue last reads as it (a red lighter than
    // L 0.8 holds under 0.08 chroma).
    let reads = |at: f64| reads_as(lightness::mapped([at, a, b]), sector);
    if reads(edge) {
        return HueBound::To(edge);
    }
    if !reads(l) {
        return HueBound::Stuck;
    }
    let (mut lo, mut hi) = (l, edge);
    for _ in 0..24 {
        let mid = f64::midpoint(lo, hi);
        if reads(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    HueBound::To(lo)
}

#[cfg(test)]
#[path = "semantic_tests.rs"]
mod tests;
