//! The Rekindle mark's colours (owner 2026-12-03, item 12a: "the logo and
//! colours need to mesh with the skin just like they did with xfire"). The
//! Host draws Rekindle's flame wherever a pack drew Xfire's logo
//! (`skin_tree::brand`); the flame keeps its shape and takes its colours
//! from the pack, by placement:
//!
//! - `main`, `chat`, `popup`: the logo nodes of the buddy list, the
//!   conversation window (the Community window composed from it too) and
//!   the popups;
//! - `title`: the title strip's logo;
//! - `menu`: the renamed menu title the Host draws the mark on (XGlow's
//!   `FileMenu`).
//!
//! Each placement has six tones: `start`, `mid` and `end` (the outer
//! flame's run, top to bottom), `highlight` (its core), `shadow` (its
//! foot) and `word` (the wordmark's letters). The importer measures them
//! from the art each mark replaces (`import::mark_palette`) and writes them
//! into the variant's tokens; the types are opaque colours. A package that
//! lacks them follows its own text colours: the flame `accent.text`, its
//! core and word `text.primary` (the defaults below are only the registry's
//! structural floor, never reached by a built-in, which the tests check).

use super::table::{c4, same_as};
use super::{Class, Defaults, TokenEntry, TokenType};

/// The mark placements, in token order.
pub const PLACEMENTS: [&str; 5] = ["main", "chat", "popup", "title", "menu"];

/// The tones of one placement, in token order.
pub const TONES: [&str; 6] = ["start", "mid", "end", "highlight", "shadow", "word"];

/// `accent.text`'s defaults: the flame's tones when a package sets none.
const ACCENT: Defaults = c4("#3491d8", "#0a5a9c", "#8cc4ff", "#0b4f8a");
/// `text.primary`'s defaults: the core and the word when a package sets none.
const TEXT: Defaults = c4("#e7e7e7", "#1a1a1a", "#ffffff", "#000000");
/// What the flame's tones follow, and what its core and word follow.
const FLAME: (&str, Defaults) = ("accent.text", ACCENT);
const CORE: (&str, Defaults) = ("text.primary", TEXT);

/// One tone's row: it follows `follows` (whose `defaults` it shares) when
/// a package sets that and omits the tone.
const fn tone(
    id: &'static str,
    css: &'static str,
    (follows, defaults): (&'static str, Defaults),
) -> TokenEntry {
    same_as(
        TokenEntry {
            id,
            css,
            ty: TokenType::OpaqueColor,
            defaults,
            derivation: None,
            constraints: &[],
            class: Class::Themeable,
        },
        follows,
    )
}

macro_rules! marks {
    ($($p:literal),+) => {
        [$(
            tone(concat!("mark.", $p, ".start"), concat!("--color-xfire-mark-", $p, "-start"), FLAME),
            tone(concat!("mark.", $p, ".mid"), concat!("--color-xfire-mark-", $p, "-mid"), FLAME),
            tone(concat!("mark.", $p, ".end"), concat!("--color-xfire-mark-", $p, "-end"), FLAME),
            tone(concat!("mark.", $p, ".highlight"), concat!("--color-xfire-mark-", $p, "-highlight"), CORE),
            tone(concat!("mark.", $p, ".shadow"), concat!("--color-xfire-mark-", $p, "-shadow"), FLAME),
            tone(concat!("mark.", $p, ".word"), concat!("--color-xfire-mark-", $p, "-word"), CORE),
        )+]
    };
}

/// Every mark row: [`PLACEMENTS`] by [`TONES`].
pub const MARK: [TokenEntry; PLACEMENTS.len() * TONES.len()] =
    marks!("main", "chat", "popup", "title", "menu");

/// The token id of `placement`'s `tone`.
#[must_use]
pub fn id(placement: &str, tone: &str) -> String {
    format!("mark.{placement}.{tone}")
}

/// Whether `id` is a mark row.
#[must_use]
pub fn is_mark(id: &str) -> bool {
    MARK.iter().any(|e| e.id == id)
}

#[cfg(test)]
#[test]
fn the_rows_are_every_placement_by_every_tone_in_order() {
    let want: Vec<String> = PLACEMENTS
        .iter()
        .flat_map(|p| TONES.iter().map(move |t| id(p, t)))
        .collect();
    let got: Vec<&str> = MARK.iter().map(|e| e.id).collect();
    assert_eq!(got, want);
    for e in &MARK {
        assert_eq!(
            e.css,
            format!("--color-xfire-{}", e.id.replace('.', "-")),
            "{}",
            e.id
        );
    }
}
