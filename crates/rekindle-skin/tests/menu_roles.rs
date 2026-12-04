//! The popup menus' roles (menu sweep F1/F2): every built-in's menus read
//! (WCAG 1.4.3) in the pack's own menu ink on a ground of the pack's menu
//! colour, with a second, dimmer ink for refused items, while the menu bar's
//! titles keep the pack's exact colours.

use std::collections::BTreeMap;

use rekindle_skin::access::science::{linear, luminance, oklab};
use rekindle_skin::registry::{resolve, Base, ENTRIES};
use rekindle_skin::{access, builtin, manifest, package, tokens};
use rekindle_types::dto::skin::TokenValue;

fn variant_of(id: &str) -> (BTreeMap<String, TokenValue>, Base) {
    let pack = builtin::PACKS.iter().find(|p| p.id == id).unwrap();
    let pkg = package::read(pack.bytes).unwrap();
    let m = manifest::parse(&pkg).unwrap();
    let v = &m.variants[0];
    let t = tokens::parse(&v.tokens, pkg.get(&v.tokens).unwrap()).unwrap();
    (t, Base::of(v.base, v.contrast))
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (luminance(linear(a)), luminance(linear(b)));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn served(id: &str) -> BTreeMap<&'static str, [u8; 3]> {
    let (t, base) = variant_of(id);
    resolve(ENTRIES, base, &t)
        .into_iter()
        .filter_map(|(e, v)| match v {
            TokenValue::Color { r, g, b, .. } => Some((e.id, [r, g, b])),
            _ => None,
        })
        .collect()
}

/// Every pair a popup menu draws (its items, refused items and their
/// reasons, highlighted items, its focus ring) passes on every built-in.
/// Fail-without: menus on the menu bar's pack-exact ground measure Classic's
/// `.context-menu-item[data-disabled]` at 1.32:1 (`text.disabled` on
/// `#aeaeae`), and no lightness of either passes.
#[test]
fn every_menu_pair_passes_on_every_builtin() {
    let mut failing = Vec::new();
    for pack in &builtin::PACKS {
        let (t, base) = variant_of(pack.id);
        for m in access::measured(base, &resolve(ENTRIES, base, &t)) {
            let menu = m.rule.contains("menu-") || m.ground.contains("menu.bg");
            if menu && !m.passes() {
                failing.push(format!(
                    "{}: {} {} on {}: {:.2}",
                    pack.id, m.rule, m.fg, m.ground, m.ratio
                ));
            }
        }
    }
    assert!(failing.is_empty(), "{failing:#?}");
}

/// The refused ink is a second ink: dimmer on the menu ground than the
/// menu's own ink, never the same colour.
#[test]
fn the_refused_ink_is_dimmer_than_the_menu_ink() {
    for pack in &builtin::PACKS {
        let s = served(pack.id);
        let ground = s["menu.bg"];
        let ink = contrast(s["menu.text"], ground);
        let refused = contrast(s["menu.text-disabled"], ground);
        assert!(
            refused >= 4.5 && ink > refused * 1.2,
            "{}: ink {ink:.2}, refused {refused:.2}",
            pack.id
        );
    }
}

/// The menu ground and ink trace to the pack's menu-bar colours: their Oklab
/// hue and chroma (a, b) are the menu bar's, only their lightness moved; and no walk
/// moves the menu bar's own colours for a menu pair (its titles keep the
/// pack's colours, moved only for their own pair).
#[test]
fn the_menu_ground_is_the_menu_bar_colour_in_another_lightness() {
    for pack in &builtin::PACKS {
        let s = served(pack.id);
        for (menu, bar) in [("menu.bg", "menubar.bg"), ("menu.text", "menubar.text")] {
            let [_, a0, b0] = oklab(linear(s[bar]));
            let [_, a, b] = oklab(linear(s[menu]));
            assert!(
                (a - a0).abs() < 0.01 && (b - b0).abs() < 0.01,
                "{}: {menu} {:?} from {bar} {:?}",
                pack.id,
                s[menu],
                s[bar]
            );
        }
    }
    for notice in NOTICES {
        for line in notice.lines() {
            let moves_bar =
                line.starts_with("  menubar.bg: #") || line.starts_with("  menubar.text: #");
            assert!(
                !(moves_bar && (line.contains("menu.bg") || line.contains(" menu.text"))),
                "{line}"
            );
        }
    }
}

const NOTICES: [&str; 11] = [
    include_str!("../builtin/symbiosis.NOTICE"),
    include_str!("../builtin/xfire-classic.NOTICE"),
    include_str!("../builtin/combat.NOTICE"),
    include_str!("../builtin/onyx.NOTICE"),
    include_str!("../builtin/spacecowboy.NOTICE"),
    include_str!("../builtin/stealthx.NOTICE"),
    include_str!("../builtin/total-chaos.NOTICE"),
    include_str!("../builtin/xslimfire.NOTICE"),
    include_str!("../builtin/alloy.NOTICE"),
    include_str!("../builtin/simple-x.NOTICE"),
    include_str!("../builtin/xglow.NOTICE"),
];
