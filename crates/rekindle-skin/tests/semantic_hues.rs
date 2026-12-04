//! Semantic hues keep their identity on every built-in (roles slice 2
//! item 1): danger reads as red and success as green (a hue sector, a
//! chroma floor and a lightness band, `access::semantic`) while their pairs
//! pass; and the toasts paint with those pack roles, never a registry fill.

use std::collections::BTreeMap;

use rekindle_skin::access::semantic;
use rekindle_skin::registry::{pack_roles, resolve, Base, ENTRIES};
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

/// Every semantic role of every built-in reads as its hue, and every pair
/// that names one passes.
/// Fail-without: the base walk drove Alloy's `danger.text` to `#3f0000`
/// and `success.text` to `#001a00`, and XGlow's `danger.text` to `#ffe1d4`.
#[test]
fn every_builtin_keeps_its_semantic_hues() {
    let mut wrong = Vec::new();
    for pack in &builtin::PACKS {
        let (t, base) = variant_of(pack.id);
        let served = resolve(ENTRIES, base, &t);
        for (id, sector) in semantic::SEMANTIC_ROLES {
            let Some((_, TokenValue::Color { r, g, b, .. })) =
                served.iter().find(|(e, _)| e.id == id)
            else {
                continue;
            };
            if !semantic::reads_as([*r, *g, *b], sector) {
                wrong.push(format!("{}: {id} #{r:02x}{g:02x}{b:02x}", pack.id));
            }
        }
        for m in access::measured(base, &served) {
            if semantic::sector(&m.fg).is_some() && !m.passes() {
                wrong.push(format!(
                    "{}: {} {} on {}: {:.2}",
                    pack.id, m.rule, m.fg, m.ground, m.ratio
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The toast backgrounds (`08-community-events.css`) are pack roles, so a
/// pack's toast takes its own success, danger and accent colours.
#[test]
fn toasts_paint_with_pack_roles() {
    let sheet = include_str!("../../../src/styles/theme/08-community-events.css");
    for class in [".toast-success", ".toast-error", ".toast-info"] {
        let at = sheet
            .find(&format!("{class} {{"))
            .unwrap_or_else(|| panic!("{class}"));
        let body = &sheet[at..at + sheet[at..].find('}').unwrap()];
        let var = body
            .split("var(")
            .nth(1)
            .and_then(|v| v.split(')').next())
            .unwrap_or_else(|| panic!("{class} has no colour"));
        let role = ENTRIES.iter().find(|e| e.css == var).map(|e| e.id);
        assert!(
            role.is_some_and(pack_roles::is_role),
            "{class}: {var} is not a pack role"
        );
    }
}
