use std::collections::BTreeMap;

use rekindle_types::dto::skin::TokenValue;

use super::*;
use crate::access;

fn colour(hex: u32) -> TokenValue {
    let [_, r, g, b] = hex.to_be_bytes();
    TokenValue::Color { r, g, b, a: 255 }
}

fn rgb_at(t: &BTreeMap<String, TokenValue>, id: &str) -> [u8; 3] {
    rgb(t, id).unwrap_or_else(|| panic!("{id} unset"))
}

#[test]
fn a_skin_with_no_ground_has_no_seeds_and_keeps_the_registry() {
    let mut t = BTreeMap::from([("accent.text".to_owned(), colour(0x3c_98df))]);
    assert_eq!(derive(&mut t, Base::Dark), [] as [&str; 0]);
    assert_eq!(t.len(), 1);
}

#[test]
fn every_role_is_derived_from_a_ground_and_text_alone() {
    let mut t = BTreeMap::from([
        ("bg.primary".to_owned(), colour(0x00_0000)),
        ("text.status".to_owned(), colour(0xcc_cccc)),
    ]);
    let set = derive(&mut t, Base::Dark);
    let mut sorted = set.clone();
    sorted.sort_unstable();
    let mut roles = PACK_ROLES.to_vec();
    roles.sort_unstable();
    assert_eq!(sorted, roles);
    // No hue in the pack: a neutral raise of its text into its ground.
    assert_eq!(rgb_at(&t, "accent.fill"), mix([0xcc; 3], [0; 3], 250));
    let danger = rgb_at(&t, "danger.fill");
    assert_eq!(
        access::danger_failures(danger, rgb_at(&t, "accent.fill")),
        [] as [rekindle_types::dto::skin::SkinRule; 0]
    );
    assert!(is_green(rgb_at(&t, "success.fill")));
}

#[test]
fn a_red_or_deutan_green_hue_reads_as_danger_and_blue_does_not() {
    // Space Cowboy's red, Total Chaos's green, Symbiosis's blue.
    assert!(hue_reads_as_danger([0xed, 0x49, 0x39]));
    assert!(hue_reads_as_danger([0x3c, 0xc8, 0x00]));
    assert!(!hue_reads_as_danger([0x16, 0x7b, 0xc0]));
}

#[test]
fn a_pack_red_is_its_danger_and_a_pack_green_its_success() {
    let mut t = BTreeMap::from([
        ("bg.primary".to_owned(), colour(0x00_0000)),
        ("accent.fill".to_owned(), colour(0x14_1414)),
        ("bg.panel".to_owned(), colour(0x00_0000)),
        ("bg.status".to_owned(), colour(0x00_0000)),
        ("accent.text".to_owned(), colour(0xc8_3a32)),
        ("success.text".to_owned(), colour(0x1f_7a00)),
    ]);
    derive(&mut t, Base::Dark);
    assert_eq!(rgb_at(&t, "danger.fill"), [0xc8, 0x3a, 0x32]);
    assert_eq!(rgb_at(&t, "success.fill"), [0x1f, 0x7a, 0x00]);
    assert_eq!(rgb_at(&t, "link"), [0xc8, 0x3a, 0x32]);
}

#[test]
fn a_pack_red_that_cannot_carry_light_text_gives_way_to_a_derived_red() {
    // Space Cowboy's own red under white text reads 3.6:1.
    let mut t = BTreeMap::from([
        ("bg.primary".to_owned(), colour(0x00_0000)),
        ("accent.fill".to_owned(), colour(0x14_1414)),
        ("accent.text".to_owned(), colour(0xed_4939)),
    ]);
    derive(&mut t, Base::Dark);
    let danger = rgb_at(&t, "danger.fill");
    assert_ne!(danger, [0xed, 0x49, 0x39]);
    assert!(access::is_red(danger));
}

#[test]
fn a_synthesised_red_is_red_at_every_ladder_lightness() {
    for l in ladder(0.5) {
        if let Some(c) = synthesised(danger_hue(), l) {
            assert!(access::is_red(c), "{c:?} at {l}");
        }
    }
}
