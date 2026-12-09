//! The body roles (roles slice 2 item 6): the grounds, body text, presence
//! tones, mention tones and danger text a skinned window paints its body
//! with, which a pack that does not name them is served from its own
//! colours, never from the registry's base default, as the pack roles are
//! ([`super::pack_roles`]).
//!
//! Two steps, both reading only the pack's colours and the roles before:
//!
//! * [`grounds`], before the pack roles: every ground the pack lacks is its
//!   primary ground (else its first ground, [`super::pack_roles::seeds`]),
//!   and `text.base` and `text.primary` are its text reading best on it.
//!   A row the registry derives from another (`bg.dark` is `bg.primary`)
//!   is never set: it follows its source, which the pack names or this sets.
//! * [`tones`], after the pack roles: presence and mentions keep the hue
//!   that names them (Xfire's green online, amber away, red busy, blue in
//!   game, grey offline) in the pack's colours. A status the pack names as
//!   its dot (or as its text, when that has a hue) is that colour. Online
//!   and busy take the hues of its success and danger fills; away and in
//!   game a colour of the pack's own in their hue, else that hue. Every
//!   derived hued dot ([`super::pack_roles::synthesised`]) starts halfway
//!   between the lightness of its danger and success fills and its text (a
//!   dot reads on the ground as its text does); offline is a grey at the
//!   fills' lightness (it is a fill under the text on fills).
//!   `danger.text` is its danger fill.
//!   `mention.self` is its danger text, `mention.role` its link,
//!   `mention.everyone` its away tone. Each `-text` tone starts as its dot.
//!   A status takes the first of its candidates S1's distance from the
//!   statuses before it (online, busy, away, in game, offline), stepping its
//!   lightness.
//!
//! Derived at import only (`import::walk::settle`): the package carries
//! every body role, so the validator and the dialog walk measure at load
//! the values the package holds. The walks settle every derived colour with
//! the pack's own (the semantic hues stay in their band,
//! [`crate::access::semantic`]).

use std::collections::BTreeMap;

use rekindle_types::dto::skin::TokenValue;

use super::pack_roles::{self, rgb, GROUNDS};
use crate::access::science::{distance, linear, oklch, Vision};
use crate::access::MIN_DISTANCE;
use crate::lightness;

/// The grounds a body paints, beyond the pack's seed grounds.
const BODY_GROUNDS: [&str; 3] = ["bg.base", "bg.dark", "bg.tertiary"];

/// The roles [`tones`] sets.
pub const TONES: [&str; 13] = [
    "danger.text",
    "status.online",
    "status.online-text",
    "status.away",
    "status.away-text",
    "status.busy",
    "status.ingame",
    "status.ingame-text",
    "status.offline",
    "status.offline-text",
    "mention.self",
    "mention.role",
    "mention.everyone",
];

/// The amber away and blue in-game hues (OKLCH), and the sectors a pack's
/// own colour reads as them in.
const AWAY_HUE: f64 = 85.0;
const AWAY_SECTOR: (f64, f64) = (60.0, 105.0);
const INGAME_HUE: f64 = 235.0;
const INGAME_SECTOR: (f64, f64) = (200.0, 270.0);
/// The lightness steps a derived tone takes from its first, to stand S1's
/// distance from the statuses before it.
const STEP: f64 = 0.04;
const STEPS: u32 = 12;
/// How far past S1's floor a derived status starts, so the walks can move
/// it without bringing two statuses under the floor.
const MARGIN: f64 = 5.0;
/// The least chroma a colour of the pack's own needs to read as a hue.
const MIN_CHROMA: f64 = 0.08;

/// Whether `id` is a body role (set by [`grounds`] or [`tones`]).
#[must_use]
pub fn is_role(id: &str) -> bool {
    GROUNDS.contains(&id)
        || BODY_GROUNDS.contains(&id)
        || id == "text.base"
        || id == "text.primary"
        || TONES.contains(&id)
}

fn put(
    tokens: &mut BTreeMap<String, TokenValue>,
    set: &mut Vec<&'static str>,
    id: &'static str,
    c: Option<[u8; 3]>,
) {
    // A row the registry derives from another row (`bg.dark` is
    // `bg.primary`) follows its source as that walks: it is not set.
    let derives = super::entry_in(super::ENTRIES, id).is_some_and(|e| e.derivation.is_some());
    if let Some(c) = c.filter(|_| !derives) {
        if !tokens.contains_key(id) {
            tokens.insert(id.to_owned(), lightness::color(c));
            set.push(id);
        }
    }
}

/// Sets the grounds and body text `tokens` lacks (see the module doc); a
/// skin with no ground is left as it is. Returns the roles it set.
///
/// The secondary panels' ground starts at the pack's InfoView ground
/// (`profile.bg`) where the pack names one: Xfire skins author their
/// raised panes in that colour, and the InfoView keeps it as its own role
/// however far the walk then moves `bg.secondary`; the panels' ground
/// starts at its chat view ground (`bg.chat`) the same way.
pub fn grounds(tokens: &mut BTreeMap<String, TokenValue>) -> Vec<&'static str> {
    // Before the seeds: a pack's view grounds are its grounds.
    let mut set = Vec::new();
    let info = rgb(tokens, "profile.bg");
    put(tokens, &mut set, "bg.secondary", info);
    let chat = rgb(tokens, "bg.chat");
    put(tokens, &mut set, "bg.panel", chat);
    let Some((ground, text)) = pack_roles::seeds(tokens) else {
        return set;
    };
    let primary = rgb(tokens, "bg.primary").unwrap_or(ground);
    for id in GROUNDS.into_iter().chain(BODY_GROUNDS) {
        put(tokens, &mut set, id, Some(primary));
    }
    put(tokens, &mut set, "text.base", Some(text));
    put(tokens, &mut set, "text.primary", Some(text));
    set
}

/// The pack's own colour reading as a hue in `sector`, from its named
/// colours (`tokens` before any derivation of tones), in key order.
fn own_in(tokens: &BTreeMap<String, TokenValue>, sector: (f64, f64)) -> Option<[u8; 3]> {
    tokens.values().find_map(|v| match v {
        TokenValue::Color { r, g, b, .. } => {
            let c = [*r, *g, *b];
            let (chroma, hue) = oklch(linear(c));
            (chroma >= MIN_CHROMA && (sector.0..=sector.1).contains(&hue)).then_some(c)
        }
        _ => None,
    })
}

/// Sets the presence, mention and danger tones `tokens` lacks (see the
/// module doc), after [`pack_roles::derive`]. Returns the roles it set.
pub fn tones(tokens: &mut BTreeMap<String, TokenValue>) -> Vec<&'static str> {
    let Some((_, text)) = pack_roles::seeds(tokens) else {
        return Vec::new();
    };
    // The derived tones are fills too (status dots, pending buttons under
    // the text on fills): they start at the lightness of the pack's danger
    // and success fills, which the pack roles chose to carry that text,
    // else at its accent text's.
    let fills: Vec<f64> = ["danger.fill", "success.fill"]
        .iter()
        .filter_map(|id| rgb(tokens, id))
        .map(|c| lightness::oklab(c)[0])
        .collect();
    let fill_l = if fills.is_empty() {
        lightness::oklab(rgb(tokens, "accent.text").unwrap_or(text))[0]
    } else {
        fills.iter().sum::<f64>() / f64::from(u32::try_from(fills.len()).unwrap_or(1))
    };
    // A hued dot starts halfway to its text, where it reads on the ground
    // as its text does; offline, a fill under the text on fills, at the
    // fills' lightness.
    let accent_l = f64::midpoint(fill_l, lightness::oklab(text)[0]);
    // The tone's hue at the accent's lightness, then a step lighter and
    // darker at a time (S1 keeps the statuses apart).
    let ladder = |hue: f64| -> Vec<Option<[u8; 3]>> {
        (0..=STEPS)
            .flat_map(|i| {
                let d = STEP * f64::from(i);
                [accent_l + d, accent_l - d]
            })
            .map(|l| pack_roles::synthesised(hue, l))
            .collect()
    };
    let mut chosen: Vec<[u8; 3]> = Vec::new();
    let mut pick = |own: Option<[u8; 3]>, rest: Vec<Option<[u8; 3]>>| {
        let first = own.into_iter().chain(rest.into_iter().flatten());
        let all: Vec<[u8; 3]> = first.collect();
        let c = all
            .iter()
            .copied()
            .find(|c| {
                chosen
                    .iter()
                    .all(|o| distance(*c, *o, Vision::Normal) >= MIN_DISTANCE + MARGIN)
            })
            .or_else(|| all.first().copied());
        chosen.extend(c);
        c
    };
    let danger = rgb(tokens, "danger.fill");
    // A status the pack names, as its dot or, when that has a hue, its
    // text (an offline text in the body's white is no dot).
    let own = |id: &str| {
        rgb(tokens, id).or_else(|| {
            rgb(tokens, &format!("{id}-text")).filter(|c| oklch(linear(*c)).0 >= MIN_CHROMA)
        })
    };
    // Online and busy take the hue of the pack's success and danger fills
    // at a dot's lightness.
    let hue_of = |id: &str| rgb(tokens, id).map(|c| oklch(linear(c)).1);
    let online = pick(
        own("status.online"),
        hue_of("success.fill").map(&ladder).unwrap_or_default(),
    );
    let busy = pick(
        own("status.busy"),
        hue_of("danger.fill").map(&ladder).unwrap_or_default(),
    );
    let away = pick(
        own("status.away").or_else(|| own_in(tokens, AWAY_SECTOR)),
        ladder(AWAY_HUE),
    );
    let ingame = pick(
        own("status.ingame").or_else(|| own_in(tokens, INGAME_SECTOR)),
        ladder(INGAME_HUE),
    );
    // Offline is grey, then greys stepping from there.
    let dim_l = fill_l;
    let greys = (0..=STEPS)
        .flat_map(|i| {
            let d = STEP * f64::from(i);
            [dim_l + d, dim_l - d]
        })
        .map(|l| Some(lightness::from_oklab([l.clamp(0.0, 1.0), 0.0, 0.0])))
        .collect();
    let offline = pick(own("status.offline"), greys);
    let mut set = Vec::new();
    put(tokens, &mut set, "danger.text", danger);
    let danger_text = rgb(tokens, "danger.text");
    for (id, c) in [
        ("status.online", online),
        ("status.online-text", online),
        ("status.away", away),
        ("status.away-text", away),
        ("status.busy", busy),
        ("status.ingame", ingame),
        ("status.ingame-text", ingame),
        ("status.offline", offline),
        ("status.offline-text", offline),
        ("mention.self", danger_text),
        ("mention.role", rgb(tokens, "link")),
        ("mention.everyone", away),
    ] {
        put(tokens, &mut set, id, c);
    }
    set
}

#[cfg(test)]
#[path = "body_roles_tests.rs"]
mod tests;
