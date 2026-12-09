//! The floor a glyph label's ink keeps on its ground (roles slice 2 item 3,
//! lead 2026-12-03): a face measured from a pack's art ([`super::glyph_face`])
//! takes that art's colours, but the Host draws its own words and glyph
//! with them, so they must read. Total Chaos's Communities word took its
//! Files art's ink, which reads about 1.3:1 on that art's ground in the
//! Normal state: a contrast failure, whatever the art did.
//!
//! The floor holds in the states a label rests in ([`held`]: normal, hover,
//! selected). A disabled control is exempt (WCAG 1.4.3 and 1.4.11 "inactive
//! user interface component"), and the pressed frame shows only while the
//! pointer holds it, so both keep the art's ink (Symbiosis's white
//! clapperboard on its orange pressed plate). The floor is WCAG's for what
//! the label draws: a word is text (1.4.3,
//! 4.5:1; 3:1 only when its cover is large text, 24 px tall), a glyph a
//! graphic (1.4.11, 3:1). An ink under the floor on any ground row keeps
//! its Oklab hue and chroma and moves its lightness ([`crate::lightness`]),
//! away from the ground first, the smallest move that clears the floor on
//! every row; through the ground only when away cannot (a mid-tone ground
//! only white or black clears).

use rekindle_types::dto::skin::RegionState;

use crate::colour;
use crate::lightness;

/// WCAG 1.4.3's floor for text, and 1.4.11's (also large text's).
const TEXT: f64 = 4.5;
const LARGE: f64 = 3.0;
/// Large text: 18 pt, 24 CSS px (WCAG 2.2 "large scale").
const LARGE_PX: u16 = 24;

/// The floor for a label: a word's (`worded`) whose cover is `height` px
/// tall, else a glyph's.
#[must_use]
pub fn floor(worded: bool, height: u16) -> f64 {
    if worded && height < LARGE_PX {
        TEXT
    } else {
        LARGE
    }
}

/// Whether the floor holds in `state` (see the module doc).
#[must_use]
pub fn held(state: RegionState) -> bool {
    matches!(
        state,
        RegionState::Normal | RegionState::Hover | RegionState::Selected
    )
}

fn worst(ink: [u8; 3], grounds: &[[u8; 3]]) -> f64 {
    grounds
        .iter()
        .map(|g| colour::contrast(ink, *g))
        .fold(f64::INFINITY, f64::min)
}

/// `ink`, or its lightness moved until it reads at `floor` on every one of
/// `grounds`; `ink` when it already does, or when no lightness does.
#[must_use]
pub fn readable(ink: [u8; 3], grounds: &[[u8; 3]], floor: f64) -> [u8; 3] {
    if grounds.is_empty() || worst(ink, grounds) >= floor {
        return ink;
    }
    let count = f64::from(u32::try_from(grounds.len()).unwrap_or(u32::MAX));
    let mean = grounds.iter().map(|g| colour::luminance(*g)).sum::<f64>() / count;
    let away = colour::luminance(ink) >= mean;
    [away, !away]
        .into_iter()
        .find_map(|up| {
            lightness::walk(ink, up, |c| {
                Ok::<_, std::convert::Infallible>(worst(c, grounds) >= floor)
            })
            .ok()
            .flatten()
        })
        .unwrap_or(ink)
}

#[cfg(test)]
#[path = "glyph_ink_tests.rs"]
mod tests;
