use std::collections::BTreeMap;

use rekindle_types::dto::skin::TokenValue;

use super::{grounds, tones, TONES};
use crate::access::science::{linear, oklch};
use crate::lightness;
use crate::registry::{pack_roles, Base};

fn colour(c: [u8; 3]) -> TokenValue {
    lightness::color(c)
}

fn rgb_at(t: &BTreeMap<String, TokenValue>, id: &str) -> [u8; 3] {
    match t.get(id) {
        Some(TokenValue::Color { r, g, b, .. }) => [*r, *g, *b],
        v => panic!("{id}: {v:?}"),
    }
}

fn hue(c: [u8; 3]) -> f64 {
    oklch(linear(c)).1
}

#[test]
fn a_pack_with_one_ground_and_one_text_serves_them_on_every_body_ground() {
    let mut t = BTreeMap::from([
        ("bg.panel".to_owned(), colour([0x20, 0x30, 0x20])),
        ("text.secondary".to_owned(), colour([0xd0, 0xe0, 0xd0])),
    ]);
    grounds(&mut t);
    let derives = |id: &str| {
        crate::registry::entry_in(crate::registry::ENTRIES, id)
            .is_some_and(|e| e.derivation.is_some())
    };
    let (ground, text) = ([0x20, 0x30, 0x20], [0xd0, 0xe0, 0xd0]);
    for (id, want) in [
        ("bg.base", ground),
        ("bg.dark", ground),
        ("bg.primary", ground),
        ("bg.status", ground),
        ("bg.tertiary", ground),
        ("text.base", text),
        ("text.primary", text),
    ] {
        if derives(id) {
            assert!(!t.contains_key(id), "{id} follows its source");
        } else {
            assert_eq!(rgb_at(&t, id), want, "{id}");
        }
    }
}

#[test]
fn tones_keep_their_hue_in_the_packs_colours() {
    let mut t = BTreeMap::from([
        ("bg.primary".to_owned(), colour([0x10, 0x10, 0x10])),
        ("text.base".to_owned(), colour([0xe0, 0xe0, 0xe0])),
        ("accent.text".to_owned(), colour([0xc0, 0x50, 0xd0])),
    ]);
    grounds(&mut t);
    pack_roles::derive(&mut t, Base::Dark);
    tones(&mut t);
    for id in TONES {
        assert!(t.contains_key(id), "{id}");
    }
    let close = |a: f64, b: f64| (a - b).abs() < 3.0;
    assert!(close(
        hue(rgb_at(&t, "status.busy")),
        hue(rgb_at(&t, "danger.fill"))
    ));
    assert!(close(
        hue(rgb_at(&t, "status.online")),
        hue(rgb_at(&t, "success.fill"))
    ));
    assert_eq!(rgb_at(&t, "mention.role"), rgb_at(&t, "link"));
    let away = hue(rgb_at(&t, "status.away"));
    let ingame = hue(rgb_at(&t, "status.ingame"));
    assert!((60.0..=105.0).contains(&away), "away hue {away}");
    assert!((200.0..=270.0).contains(&ingame), "in-game hue {ingame}");
    // Halfway between the pack's fills' lightness and its text's.
    let l = |id: &str| lightness::oklab(rgb_at(&t, id))[0];
    let fills = f64::midpoint(l("danger.fill"), l("success.fill"));
    let start = f64::midpoint(fills, l("text.base"));
    assert!(
        (l("status.away") - start).abs() < 0.01,
        "{}",
        l("status.away")
    );
}

#[test]
fn a_pack_colour_in_a_tones_hue_is_that_tone() {
    let blue = [0x20, 0x70, 0xe0];
    let mut t = BTreeMap::from([
        ("bg.primary".to_owned(), colour([0x10, 0x10, 0x10])),
        ("text.base".to_owned(), colour([0xe0, 0xe0, 0xe0])),
        ("accent.text".to_owned(), colour(blue)),
    ]);
    grounds(&mut t);
    pack_roles::derive(&mut t, Base::Dark);
    tones(&mut t);
    assert_eq!(rgb_at(&t, "status.ingame"), blue);
}

/// Fail-without: the InfoView colour moved to `profile.bg` and the
/// secondary panels' ground fell to the pack's list ground, which XSlimFire
/// could not settle (its stage buttons' text on `bg.tertiary`).
#[test]
fn the_secondary_ground_starts_at_the_packs_infoview_ground() {
    let mut t = BTreeMap::from([
        ("bg.primary".to_owned(), colour([0x10, 0x10, 0x10])),
        ("profile.bg".to_owned(), colour([0x30, 0x40, 0x50])),
        ("text.base".to_owned(), colour([0xe0, 0xe0, 0xe0])),
    ]);
    let set = grounds(&mut t);
    assert_eq!(rgb_at(&t, "bg.secondary"), [0x30, 0x40, 0x50]);
    assert!(set.contains(&"bg.secondary"));
}

/// Fail-without: the chat view ground moved to `bg.chat` and the panels'
/// ground fell to the pack's list ground.
#[test]
fn the_panel_ground_starts_at_the_packs_chat_view_ground() {
    let mut t = BTreeMap::from([
        ("bg.primary".to_owned(), colour([0x10, 0x10, 0x10])),
        ("bg.chat".to_owned(), colour([0x24, 0x28, 0x30])),
        ("text.base".to_owned(), colour([0xe0, 0xe0, 0xe0])),
    ]);
    let set = grounds(&mut t);
    assert_eq!(rgb_at(&t, "bg.panel"), [0x24, 0x28, 0x30]);
    assert!(set.contains(&"bg.panel"));
}
