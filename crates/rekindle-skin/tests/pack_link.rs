//! Every built-in's link reads apart from its body text and keeps the
//! pack's own hue where the pack has one (roles slice 2 item 2).

use std::collections::BTreeMap;

use rekindle_skin::access::science::{distance, linear, oklch, Vision};
use rekindle_skin::access::MIN_DISTANCE;
use rekindle_skin::registry::{pack_roles, resolve, Base, ENTRIES};
use rekindle_skin::{builtin, manifest, package, tokens};
use rekindle_types::dto::skin::TokenValue;

fn variant_of(id: &str) -> (BTreeMap<String, TokenValue>, Base) {
    let pack = builtin::PACKS.iter().find(|p| p.id == id).unwrap();
    let pkg = package::read(pack.bytes).unwrap();
    let m = manifest::parse(&pkg).unwrap();
    let v = &m.variants[0];
    let t = tokens::parse(&v.tokens, pkg.get(&v.tokens).unwrap()).unwrap();
    (t, Base::of(v.base, v.contrast))
}

/// A derived link stands D2's distance apart from the pack's body text.
/// Fail-without: Alloy (`#000000`), Simple X (`#ffffff`) and Combat
/// (`#002e00`) served a link equal to their body text.
#[test]
fn every_builtin_link_stands_apart_from_its_text() {
    let mut wrong = Vec::new();
    for pack in &builtin::PACKS {
        let (t, base) = variant_of(pack.id);
        let Some((_, text)) = pack_roles::seeds(&t) else {
            continue;
        };
        let served = resolve(ENTRIES, base, &t);
        let Some((_, TokenValue::Color { r, g, b, .. })) =
            served.iter().find(|(e, _)| e.id == "link")
        else {
            continue;
        };
        let link = [*r, *g, *b];
        let apart = distance(link, text, Vision::Normal);
        // A link the pack names is its own colour (StealthX authored its
        // hyperlink in its text colour); only a derived link is held apart.
        let notice = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("builtin")
                .join(format!("{}.NOTICE", pack.id)),
        )
        .unwrap();
        let named = notice.contains("-> token link");
        if !named && apart < MIN_DISTANCE {
            wrong.push(format!(
                "{}: link {link:?} is {apart:.1} from text {text:?}",
                pack.id
            ));
        }
        // A link the derivation took from a chromatic colour keeps a hue.
        let hued = oklch(linear(link)).0 >= 0.06;
        let pack_hue = ["accent.text", "text.status", "text.secondary", "text.clan"]
            .iter()
            .filter_map(|id| match t.get(*id) {
                Some(TokenValue::Color { r, g, b, .. }) => Some([*r, *g, *b]),
                _ => None,
            })
            .any(|c| {
                oklch(linear(c)).0 >= 0.06 && distance(c, text, Vision::Normal) >= MIN_DISTANCE
            });
        if !named && pack_hue && !hued {
            wrong.push(format!("{}: link {link:?} lost the pack's hue", pack.id));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
