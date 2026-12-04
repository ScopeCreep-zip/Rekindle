//! The pack roles (PR #54 items 12b, 12e): the base rows a skinned window
//! paints its fills, links, muted text and the text on its fills with, which
//! a pack that does not name them is served from its own colours, never
//! from the registry's base default (owner: "colors need to mesh with the
//! skin just like they did with xfire").
//!
//! One derivation, two callers, as for the dialog roles
//! ([`super::dialog`]): an import derives every role the pack does not name
//! before its base walk (`import::walk::settle`), so the walk settles the
//! derived colours with the pack's own and writes them to the package; and
//! [`super::resolve`] derives the roles a package lacks at load (a package
//! imported before the roles were derived) and settles them with the dialog
//! walk, only the derived roles movable.
//!
//! The seeds are the pack's own colours: its grounds ([`GROUNDS`], the
//! first it sets) and its text ([`TEXTS`], the one reading best on that
//! ground). [`derive`] reads nothing else, no registry value; a skin that
//! sets no ground has no seeds and keeps the registry's colours (the
//! registry's own token skin, `builtin:default`). In order, each read only
//! from the seeds and the roles before it:
//!
//! * `accent.fill`: the pack's accent text or link when it has a hue that
//!   does not read as danger ([`hue_reads_as_danger`]), else a neutral raise
//!   of its text into its ground that carries its selection text. (The Xfire importer first tries the
//!   list's selection colours, `import::xfire_xml::refs`.)
//! * `accent.text`: its link, else its accent fill when that has a hue,
//!   else its text. `link`: its own hue apart from its text, else its text
//!   toward its ground ([`super::pack_link`]).
//! * `text.dim` (the muted text Host status notices take): its accent text
//!   halfway to its text (Symbiosis's own dim blue between its blue and its
//!   white), unless that reads as danger at any lightness the walks can
//!   take it to ([`distinct_from_danger`]) or is its text (no accent
//!   apart from it), then its text's lightness without its hue (Combat's
//!   dark green body text) toward its ground.
//! * `danger.fill`: the first of its colours that is red (D1) and stays
//!   apart from its accent fill (D2, D3), else a red (D1's middle hue) at
//!   its accent fill's lightness, stepped in lightness until D1-D3 pass.
//!   `success.fill` likewise: a green of its own, else a green stepped from
//!   its danger fill's lightness (the same weight), at least D2's distance
//!   from its danger.
//! * `text.on-fill`, `danger.fg` and `accent.fg`: the lightest of its
//!   selection text, text and ground (Xfire laid light text on its
//!   selection; the app lays fills as tints over dark grounds and as
//!   status fills, where only light text reads), taken to white or black
//!   when there the danger fill carries it better, or the pack's own
//!   accent does not carry it.
//!   The danger and success fills above prefer a candidate that carries
//!   that text at 4.5:1 (danger also at every tint share over the window,
//!   panel and status grounds, and 3:1 on the window and panel, D5).
//!
//! Contrast is not settled here: the base walk (import) or the dialog walk
//! (load) moves a derived role's lightness until its rendered pairs pass
//! (WCAG 1.4.3 4.5:1 text, 1.4.11 3:1 non-text), and the validator holds
//! D1-D3 on the result.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::TokenValue;

use crate::access::science::{distance, linear, oklch, Vision};
use crate::access::semantic::GREEN_HUE;
use crate::access::{self, DANGER_HUE, DANGER_MIN_CHROMA, MIN_DISTANCE};
use crate::colour;
use crate::lightness;

use super::{entry_in, Base, DefaultValue, ENTRIES};

/// Every pack role, in derivation order: a role reads only earlier ones.
pub const PACK_ROLES: [&str; 9] = [
    "accent.fill",
    "accent.text",
    "link",
    "text.dim",
    "danger.fill",
    "success.fill",
    "text.on-fill",
    "accent.fg",
    "danger.fg",
];

/// The pack's grounds, the first set seeding.
pub const GROUNDS: [&str; 5] = [
    "bg.primary",
    "bg.panel",
    "bg.secondary",
    "bg.input",
    "bg.status",
];

/// The pack's text colours; the one reading best on its ground seeds.
pub const TEXTS: [&str; 4] = ["text.base", "text.primary", "text.secondary", "text.status"];

/// Where a red of the pack's own is looked for, in order.
const RED_SEEDS: [&str; 9] = [
    "danger.text",
    "status.busy",
    "mention.self",
    "accent.text",
    "link",
    "text.base",
    "text.primary",
    "text.secondary",
    "text.status",
];

/// Where a green of the pack's own is looked for, in order.
const GREEN_SEEDS: [&str; 10] = [
    "success.text",
    "status.online",
    "status.online-text",
    "accent.text",
    "link",
    "accent.fill",
    "text.base",
    "text.primary",
    "text.secondary",
    "text.status",
];

/// The hue a derived success fill takes: the green sector's middle.
const SUCCESS_HUE: f64 = 140.0;
/// The most chroma a derived red or green takes, inside the gamut.
const MAX_CHROMA: f64 = 0.16;
/// A derived fill's lightness stays where a fill can carry readable text.
const LIGHTNESS: (f64, f64) = (0.25, 0.85);
/// The lightness steps tried away from the accent fill's.
const STEP: f64 = 0.02;
const STEPS: u32 = 30;
/// WCAG 1.4.3 and 1.4.11, as ratios.
const TEXT_FLOOR: f64 = 4.5;
const GRAPHIC_FLOOR: f64 = 3.0;

/// Whether `id` is a pack role.
#[must_use]
pub fn is_role(id: &str) -> bool {
    PACK_ROLES.contains(&id)
}

pub(super) fn rgb(tokens: &BTreeMap<String, TokenValue>, id: &str) -> Option<[u8; 3]> {
    match tokens.get(id) {
        Some(TokenValue::Color { r, g, b, .. }) => Some([*r, *g, *b]),
        _ => None,
    }
}

fn chroma_hue(c: [u8; 3]) -> (f64, f64) {
    oklch(linear(c))
}

fn chromatic(c: [u8; 3]) -> bool {
    chroma_hue(c).0 >= DANGER_MIN_CHROMA
}

fn is_green(c: [u8; 3]) -> bool {
    let (chroma, hue) = chroma_hue(c);
    chroma >= DANGER_MIN_CHROMA && (GREEN_HUE.0..=GREEN_HUE.1).contains(&hue)
}

fn lightness_of(c: [u8; 3]) -> f64 {
    lightness::oklab(c)[0]
}

/// The colour at Oklab lightness `l` and OKLCH hue `hue` with the most
/// chroma up to [`MAX_CHROMA`] the gamut holds; `None` below D1's chroma
/// floor (no red or green that reads as one at that lightness).
pub(super) fn synthesised(hue: f64, l: f64) -> Option<[u8; 3]> {
    let (sin, cos) = hue.to_radians().sin_cos();
    let at = |c: f64| [l, c * cos, c * sin];
    let (mut lo, mut hi) = (0.0_f64, MAX_CHROMA);
    if lightness::in_gamut(at(hi)) {
        lo = hi;
    } else {
        for _ in 0..24 {
            let mid = f64::midpoint(lo, hi);
            if lightness::in_gamut(at(mid)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
    }
    (lo >= DANGER_MIN_CHROMA + 0.005).then(|| lightness::from_oklab(at(lo)))
}

/// `l` first, then steps of [`STEP`] either side, within [`LIGHTNESS`].
fn ladder(l: f64) -> Vec<f64> {
    let start = l.clamp(LIGHTNESS.0, LIGHTNESS.1);
    let mut out = vec![start];
    for i in 1..=STEPS {
        let d = STEP * f64::from(i);
        for v in [start + d, start - d] {
            if (LIGHTNESS.0..=LIGHTNESS.1).contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

/// The danger hue: the middle of D1's sector.
fn danger_hue() -> f64 {
    f64::midpoint(DANGER_HUE.0, DANGER_HUE.1)
}

/// The hues a derived danger fill tries: D1's middle first, then out to
/// either edge of its sector (an orange-red stays lighter under protan
/// vision, apart from a grey accent at its lightness).
fn danger_hues() -> [f64; 5] {
    let (lo, hi) = DANGER_HUE;
    let mid = danger_hue();
    let q = (hi - lo) / 4.0;
    [mid, mid + q, mid - q, hi - 1.0, lo + 1.0]
}

/// Whether `c` as a fill reads as danger by its hue: it is red (D1), or a
/// red at its own lightness is closer to it than D2 allows in some vision
/// (Total Chaos's green under deutan vision). Lightness is left out, since
/// a derived danger can take another one; the hue is the pack's.
#[must_use]
pub fn hue_reads_as_danger(c: [u8; 3]) -> bool {
    let l = lightness_of(c).clamp(0.35, 0.75);
    access::is_red(c)
        || synthesised(danger_hue(), l)
            .is_none_or(|red| !access::danger_failures(red, c).is_empty())
}

/// Whether `c` stays apart from danger by the rule the accent is held to:
/// neutral (no hue to confuse), or a hue that does not read as danger
/// ([`hue_reads_as_danger`]). Status text a notice draws in is held to it,
/// so a status never reads as a failure.
#[must_use]
pub fn distinct_from_danger(c: [u8; 3]) -> bool {
    !chromatic(c) || !hue_reads_as_danger(c)
}

/// [`distinct_from_danger`] at every lightness a walk can take `c` to
/// (its hue and chroma kept): muted text the walks settle stays apart.
fn apart_at_every_lightness(c: [u8; 3]) -> bool {
    let [_, a, b] = lightness::oklab(c);
    (5..=19u8).all(|i| {
        let l = f64::from(i) * 0.05;
        let lit = [l, a, b];
        !lightness::in_gamut(lit) || distinct_from_danger(lightness::from_oklab(lit))
    })
}

fn mix(a: [u8; 3], b: [u8; 3], a_weight: u16) -> [u8; 3] {
    let [r, g, bl, _] = colour::mix([a[0], a[1], a[2], 255], [b[0], b[1], b[2], 255], a_weight);
    [r, g, bl]
}

/// `fill` moved away from `on` along the lightness axis until it carries
/// `on` at 4.5:1 (unchanged when it already does): the accent the walks
/// will settle under the text on fills.
fn carrying(fill: [u8; 3], on: [u8; 3]) -> [u8; 3] {
    let away = extreme(on).map(|v| 255 - v);
    (0..=1000u16)
        .rev()
        .step_by(10)
        .map(|w| mix(fill, away, w))
        .find(|c| colour::contrast(on, *c) >= TEXT_FLOOR)
        .unwrap_or(away)
}

/// A neutral fill raised from `ground` toward `text` (a quarter, then the
/// nearest weights either side): the first that carries every colour of
/// `carry` at 4.5:1, else the first that carries the first of them.
fn neutral(text: [u8; 3], ground: [u8; 3], carry: &[[u8; 3]]) -> [u8; 3] {
    let weights: Vec<u16> = (0..=15u16)
        .flat_map(|i| [250 + 50 * i, 250u16.saturating_sub(50 * (i + 1))])
        .filter(|w| *w <= 1000)
        .collect();
    let carries =
        |c: [u8; 3], on: &[[u8; 3]]| on.iter().all(|t| colour::contrast(*t, c) >= TEXT_FLOOR);
    let pick = |on: &[[u8; 3]]| {
        weights
            .iter()
            .map(|w| mix(text, ground, *w))
            .find(|c| carries(*c, on))
    };
    pick(carry)
        .or_else(|| pick(&carry[..carry.len().min(1)]))
        .unwrap_or_else(|| mix(text, ground, 250))
}

/// The pack's ground and text seeds, or `None` when it sets no ground.
#[must_use]
pub fn seeds(tokens: &BTreeMap<String, TokenValue>) -> Option<([u8; 3], [u8; 3])> {
    let ground = GROUNDS.iter().find_map(|id| rgb(tokens, id))?;
    let text = TEXTS
        .iter()
        .filter_map(|id| rgb(tokens, id))
        .max_by(|a, b| colour::contrast(*a, ground).total_cmp(&colour::contrast(*b, ground)))
        .unwrap_or_else(|| {
            let (black, white) = ([0, 0, 0], [255, 255, 255]);
            if colour::contrast(white, ground) >= colour::contrast(black, ground) {
                white
            } else {
                black
            }
        });
    Some((ground, text))
}

/// The end of the lightness axis `c` lies towards: white for a colour
/// lighter than the middle grey, else black. The walk moves the text on a
/// fill that way when the fill cannot carry it as it is.
fn extreme(c: [u8; 3]) -> [u8; 3] {
    if colour::contrast(c, [0, 0, 0]) >= colour::contrast(c, [255, 255, 255]) {
        [255, 255, 255]
    } else {
        [0, 0, 0]
    }
}

/// How well a fill candidate meets its floors: its worst contrast over
/// the floor each pair needs (1 or more passes every pair).
type Score<'a> = dyn Fn([u8; 3], [u8; 3]) -> f64 + 'a;

/// The first of `candidates` that `holds` and meets every floor with the
/// text `on`, else the first that meets them with `on` moved to its end of
/// the lightness axis (the walk then moves the text there), else, of those
/// and each of `hues` at every thousandth of lightness (a narrow window the steps
/// miss), the one that `holds` and comes closest to that (the walk then
/// settles it).
fn first_of(
    candidates: &[[u8; 3]],
    hues: &[f64],
    on: [u8; 3],
    holds: &dyn Fn([u8; 3]) -> bool,
    score: &Score<'_>,
) -> Option<[u8; 3]> {
    let held = || candidates.iter().copied().filter(|c| holds(*c));
    held()
        .find(|c| score(*c, on) >= 1.0)
        .or_else(|| held().find(|c| score(*c, extreme(on)) >= 1.0))
        .or_else(|| {
            let fine = hues.iter().flat_map(|h| {
                (250..=850u16).filter_map(move |l| synthesised(*h, f64::from(l) / 1000.0))
            });
            held()
                .chain(fine.filter(|c| holds(*c)))
                .max_by(|a, b| score(*a, extreme(on)).total_cmp(&score(*b, extreme(on))))
        })
}

/// The tint shares a fill is drawn at on `base` (`tint.fill-strong`,
/// `tint.fill`, `tint.fill-soft`, the pack's or the base's), and solid.
fn shares(tokens: &BTreeMap<String, TokenValue>, base: Base) -> Vec<u16> {
    let mut out = vec![1000];
    for id in ["tint.fill-strong", "tint.fill", "tint.fill-soft"] {
        let share = match tokens.get(id) {
            Some(TokenValue::Number(n)) => Some(*n),
            _ => entry_in(ENTRIES, id).and_then(|e| match e.defaults.on(base) {
                DefaultValue::Number(n) => Some(n),
                _ => None,
            }),
        };
        if let Some(n) = share {
            out.push(u16::try_from(n.clamp(0, 1000)).unwrap_or(1000));
        }
    }
    out
}

/// The pack's grounds as the app lays a fill on them: the window, the
/// panel and the status bar.
struct Grounds {
    window: [u8; 3],
    panel: [u8; 3],
    status: [u8; 3],
}

/// How well a danger fill `c` meets its floors with the text `on`: `on`
/// at 4.5:1 solid and at every tint share over the grounds, and `c` at
/// 3:1 on the window and panel (D5).
fn danger_score(c: [u8; 3], on: [u8; 3], grounds: &Grounds, shares: &[u16]) -> f64 {
    let edge = [grounds.window, grounds.panel]
        .into_iter()
        .map(|g| colour::contrast(c, g) / GRAPHIC_FLOOR);
    edge.fold(text_score(c, on, grounds, shares), f64::min)
}

/// [`danger_score`] without the edge: `on` on the fill, solid and at every
/// tint share over the grounds.
fn text_score(c: [u8; 3], on: [u8; 3], grounds: &Grounds, shares: &[u16]) -> f64 {
    let under = [grounds.window, grounds.panel, grounds.status];
    shares
        .iter()
        .flat_map(|s| under.iter().map(move |g| mix(c, *g, *s)))
        .map(|fill| colour::contrast(on, fill) / TEXT_FLOOR)
        .fold(f64::INFINITY, f64::min)
}

impl Grounds {
    /// The grounds as `tokens` is served on `base`: a fill is measured on
    /// the ground it will be drawn on, the pack's or, where it sets none,
    /// the base's (a measure only; no role takes a ground's value).
    fn served(tokens: &BTreeMap<String, TokenValue>, base: Base) -> Self {
        let served = super::resolve_unwalked(ENTRIES, base, tokens);
        let get = |id: &str| {
            served
                .iter()
                .find(|(e, _)| e.id == id)
                .and_then(|(_, v)| match v {
                    TokenValue::Color { r, g, b, .. } => Some([*r, *g, *b]),
                    _ => None,
                })
                .unwrap_or([0, 0, 0])
        };
        Self {
            window: get("bg.dark"),
            panel: get("bg.panel"),
            status: get("bg.status"),
        }
    }
}

/// The pack's danger fill: red (D1) and apart from the accent (D2, D3);
/// preferably one that carries `on` (4.5:1) solid and at every tint share
/// over its grounds, and stands 3:1 on the window and panel (D5).
fn danger_of(
    tokens: &BTreeMap<String, TokenValue>,
    accent: [u8; 3],
    on: [u8; 3],
    grounds: &Grounds,
    shares: &[u16],
) -> Option<[u8; 3]> {
    let candidates: Vec<[u8; 3]> = RED_SEEDS
        .iter()
        .filter_map(|id| rgb(tokens, id))
        .chain(danger_hues().into_iter().flat_map(|h| {
            ladder(lightness_of(accent))
                .into_iter()
                .filter_map(move |l| synthesised(h, l))
        }))
        .collect();
    let score = |c: [u8; 3], on: [u8; 3]| danger_score(c, on, grounds, shares);
    // Apart from the accent as it is and as the walk will take it to carry
    // the text on fills (a pack's accent that cannot carry it moves).
    let carrying = carrying(accent, on);
    let holds = |c: [u8; 3]| {
        [accent, carrying]
            .iter()
            .all(|a| access::danger_failures(c, *a).is_empty())
    };
    let best = first_of(&candidates, &danger_hues(), on, &holds, &score)?;
    if score(best, on).max(score(best, extreme(on))) >= 1.0 {
        return Some(best);
    }
    // No red both carries the text and stands 3:1 on the grounds: one that
    // carries the text, whose edge the walk settles by moving the grounds
    // (base rows it may move), never the text on it.
    let text_only = |c: [u8; 3], on: [u8; 3]| text_score(c, on, grounds, shares);
    first_of(&candidates, &danger_hues(), on, &holds, &text_only)
}

/// The pack's success fill: green, at least D2's distance from its danger;
/// preferably one that carries `on` (4.5:1).
fn success_of(
    tokens: &BTreeMap<String, TokenValue>,
    accent: [u8; 3],
    on: [u8; 3],
    danger: Option<[u8; 3]>,
) -> Option<[u8; 3]> {
    let candidates: Vec<[u8; 3]> = GREEN_SEEDS
        .iter()
        .filter_map(|id| rgb(tokens, id))
        .filter(|c| is_green(*c))
        .chain(
            ladder(lightness_of(danger.unwrap_or(accent)))
                .into_iter()
                .filter_map(|l| synthesised(SUCCESS_HUE, l)),
        )
        .collect();
    first_of(
        &candidates,
        &[SUCCESS_HUE],
        on,
        &|c| danger.is_none_or(|d| distance(c, d, Vision::Normal) >= MIN_DISTANCE),
        &|c, on| colour::contrast(c, on) / TEXT_FLOOR,
    )
}

/// Sets every pack role `tokens` lacks from the pack's own colours on
/// `base` (see the module documentation); a skin with no ground is left as
/// it is. Returns the roles it set.
pub fn derive(tokens: &mut BTreeMap<String, TokenValue>, base: Base) -> Vec<&'static str> {
    let Some((ground, text)) = seeds(tokens) else {
        return Vec::new();
    };
    let mut set = Vec::new();
    let mut put = |tokens: &mut BTreeMap<String, TokenValue>, id: &'static str, c: [u8; 3]| {
        if !tokens.contains_key(id) {
            tokens.insert(id.to_owned(), lightness::color(c));
            set.push(id);
        }
    };
    // The text on the fills: the lightest of the pack's selection text,
    // text and ground, as Xfire laid light text on its selection and the
    // app lays its fills as tints over dark grounds and as status fills,
    // where only light text reads. The fills are then chosen to carry it.
    let selected = rgb(tokens, "selection.text");
    let on = [selected, Some(text), Some(ground)]
        .into_iter()
        .flatten()
        .max_by(|a, b| colour::luminance(*a).total_cmp(&colour::luminance(*b)))
        .map_or(text, |c| {
            // A dark base whose lightest colour is still dark: its end.
            let dark = matches!(base, Base::Dark | Base::HcDark);
            if dark && extreme(c) == [0, 0, 0] {
                extreme([255, 255, 255])
            } else {
                c
            }
        });
    let carry: Vec<[u8; 3]> = [Some(on), selected].into_iter().flatten().collect();
    let named_accent = rgb(tokens, "accent.fill");
    let accent = named_accent.unwrap_or_else(|| {
        ["accent.text", "link"]
            .iter()
            .filter_map(|id| rgb(tokens, id))
            .find(|c| chromatic(*c) && !hue_reads_as_danger(*c))
            .unwrap_or_else(|| neutral(text, ground, &carry))
    });
    put(tokens, "accent.fill", accent);
    // A pack's own accent that cannot carry that text (Alloy's mid grey
    // under its grey ground) takes it to its end of the lightness axis,
    // which leaves the walk the most room to settle the accent under it.
    let on = match named_accent {
        Some(a) if colour::contrast(on, a) < TEXT_FLOOR => extreme(on),
        _ => on,
    };
    let accent_text = rgb(tokens, "accent.text")
        .or_else(|| rgb(tokens, "link"))
        .or_else(|| chromatic(accent).then_some(accent))
        .unwrap_or(text);
    put(tokens, "accent.text", accent_text);
    let link = super::pack_link::derive(tokens, ground, text, chromatic);
    put(tokens, "link", link);
    // The muted text Host status notices take: its accent halfway to its
    // text, unless that reads as danger (Space Cowboy's red accent text) or
    // the pack has no accent apart from its text, then its text toward its
    // ground.
    let dim = mix(accent_text, text, 500);
    put(
        tokens,
        "text.dim",
        if dim != text && apart_at_every_lightness(dim) {
            dim
        } else {
            // Its text's lightness without its hue (Combat's dark green body
            // text reads as danger under deutan vision), toward its ground.
            let [l, _, _] = lightness::oklab(text);
            mix(lightness::from_oklab([l, 0.0, 0.0]), ground, 700)
        },
    );
    let grounds = Grounds::served(tokens, base);
    let shares = shares(tokens, base);
    let danger =
        rgb(tokens, "danger.fill").or_else(|| danger_of(tokens, accent, on, &grounds, &shares));
    if let Some(d) = danger {
        put(tokens, "danger.fill", d);
    }
    // A danger fill that carries the text better once it is at its end of
    // the lightness axis takes the text there (the move the walk would make).
    let on = match danger {
        Some(d)
            if danger_score(d, on, &grounds, &shares) < 1.0
                && danger_score(d, extreme(on), &grounds, &shares)
                    > danger_score(d, on, &grounds, &shares) =>
        {
            extreme(on)
        }
        _ => on,
    };
    let success = rgb(tokens, "success.fill").or_else(|| success_of(tokens, accent, on, danger));
    if let Some(s) = success {
        put(tokens, "success.fill", s);
    }
    for id in ["accent.fg", "text.on-fill", "danger.fg"] {
        put(tokens, id, on);
    }
    set
}

#[cfg(test)]
#[path = "pack_roles_tests.rs"]
mod tests;
