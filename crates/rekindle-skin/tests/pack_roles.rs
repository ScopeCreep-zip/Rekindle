//! Every built-in serves every pack role from its own colours (PR #54
//! items 12b, 12e): the fills, links, muted text and the text on fills a
//! skinned window paints primary buttons, selection, toasts, banners and
//! member actions with never fall back to the registry's base default, and
//! their rendered pairs pass (WCAG 1.4.3 4.5:1 text, 1.4.11 3:1 non-text,
//! D1-D3 danger apart from the accent).

use std::collections::BTreeMap;

use rekindle_skin::registry::{dialog, DIALOG, ENTRIES};
use rekindle_skin::registry::{pack_roles, resolve, Base, DefaultValue, Defaults, TokenEntry};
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

/// The registry with every pack role's default replaced by a sentinel no
/// pack uses, the dialog rows untouched (so `resolve` still walks).
fn sentinel_table() -> Vec<TokenEntry> {
    let sentinel = DefaultValue::Color(0x7f_00_7f_ff);
    ENTRIES
        .iter()
        .map(|e| {
            let mut e = *e;
            if pack_roles::is_role(e.id) && !DIALOG.contains(&e) {
                e.defaults = Defaults {
                    dark: sentinel,
                    light: sentinel,
                    hc_dark: sentinel,
                    hc_light: sentinel,
                };
            }
            e
        })
        .collect()
}

fn served(
    table: &[TokenEntry],
    base: Base,
    t: &BTreeMap<String, TokenValue>,
) -> BTreeMap<&'static str, TokenValue> {
    resolve(table, base, t)
        .into_iter()
        .map(|(e, v)| (e.id, v))
        .collect()
}

/// The dialog roles an import reads from a pack's art (its title strip and
/// menu bar, `import::dialog_roles::with_art`), which a package keeps.
const FROM_ART: [&str; 3] = ["titlebar.start", "titlebar.end", "menubar.bg"];

/// The package as an import from before the Host derived roles would have
/// left it: no pack role and no dialog role named but those from its art.
fn stripped(t: &BTreeMap<String, TokenValue>) -> BTreeMap<String, TokenValue> {
    let mut t = t.clone();
    t.retain(|id, _| {
        !pack_roles::is_role(id) && (!dialog::is_role(id) || FROM_ART.contains(&id.as_str()))
    });
    t
}

/// The import writes every pack role into the package.
/// Fail-without: Space Cowboy, StealthX and Total Chaos lack `accent.fill`,
/// and every pack lacks `success.fill` and `text.on-fill`.
#[test]
fn every_builtin_names_every_pack_role() {
    let mut missing = Vec::new();
    for pack in &builtin::PACKS {
        let (t, _) = variant_of(pack.id);
        for id in pack_roles::PACK_ROLES {
            if !t.contains_key(id) {
                missing.push(format!("{}: {id}", pack.id));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

/// No pack role a skinned window paints with resolves to its registry
/// default: serving the pack against a registry whose pack-role defaults
/// are a sentinel changes none of them, as committed and as an older
/// package lacking every pack role is served at load.
/// Fail-without: Space Cowboy's primary buttons and info toasts take the
/// registry's #167bc0, and every pack's success toast #00892d.
#[test]
fn no_pack_role_resolves_to_a_registry_default() {
    let sentinel = sentinel_table();
    let mut leaks = Vec::new();
    for pack in &builtin::PACKS {
        let (committed, base) = variant_of(pack.id);
        for (what, t) in [
            ("committed", committed.clone()),
            ("stripped", stripped(&committed)),
        ] {
            let real = served(ENTRIES, base, &t);
            let probe = served(&sentinel, base, &t);
            for id in pack_roles::PACK_ROLES {
                if real[id] != probe[id] {
                    leaks.push(format!("{} ({what}): {id} = {:?}", pack.id, real[id]));
                }
            }
        }
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
}

/// The served pairs pass the validator, D1-D3 included, as committed and
/// with every pack role derived and settled at load.
/// Fail-without: a stripped package's derived roles served unwalked leave
/// text on its fills under 4.5:1.
#[test]
fn every_builtin_serves_pack_roles_whose_pairs_pass() {
    let mut failing = Vec::new();
    for pack in &builtin::PACKS {
        let (committed, base) = variant_of(pack.id);
        for (what, t) in [
            ("committed", committed.clone()),
            ("stripped", stripped(&committed)),
        ] {
            for rule in access::failures(base, &resolve(ENTRIES, base, &t)) {
                failing.push(format!("{} ({what}): {rule:?}", pack.id));
            }
        }
    }
    assert!(failing.is_empty(), "{failing:#?}");
}

fn rgb(v: &TokenValue) -> [u8; 3] {
    match v {
        TokenValue::Color { r, g, b, .. } => [*r, *g, *b],
        v => panic!("not a colour: {v:?}"),
    }
}

/// The WCAG 2.x contrast ratio of two opaque colours.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    use access::science::{linear, luminance};
    let (la, lb) = (luminance(linear(a)), luminance(linear(b)));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The colour a theme rule paints `selector`'s text with, as written.
fn colour_rule(sheet: &str, selector: &str) -> String {
    let at = sheet
        .find(&format!("{selector} {{"))
        .unwrap_or_else(|| panic!("{selector} has no rule"));
    let body = &sheet[at..at + sheet[at..].find('}').unwrap()];
    let colour = body
        .lines()
        .find_map(|l| l.trim().strip_prefix("color:"))
        .unwrap_or_else(|| panic!("{selector} sets no colour"));
    colour.trim().trim_end_matches(';').to_owned()
}

/// The enrolled notice ("This device is enrolled.") is a status, drawn in
/// the status role, never danger: the Host's tone selects it
/// (`rekindle_types` `NoticeTone`), the sheet paints the status tone with
/// `text.dim`, and on every built-in that role is apart from danger by
/// the accent's rule and reads 4.5:1 on the notice's grounds.
/// Fail-without: the notice was `--color-xfire-danger-text` whatever its
/// tone, and Space Cowboy's derived dim text (its red accent halfway to
/// its grey) read as danger.
#[test]
fn the_enrolled_notice_is_status_text_apart_from_danger_on_every_builtin() {
    let sheet = include_str!("../../../src/styles/theme/13-bulk-message-delete-mod-selection-.css");
    let status = colour_rule(sheet, ".community-device-notice[data-tone=\"status\"]");
    assert_eq!(status, "var(--color-xfire-text-dim)");
    let mut wrong = Vec::new();
    for pack in &builtin::PACKS {
        let (t, base) = variant_of(pack.id);
        let served = served(ENTRIES, base, &t);
        let dim = rgb(&served["text.dim"]);
        if !pack_roles::distinct_from_danger(dim) {
            wrong.push(format!("{}: text.dim {dim:?} reads as danger", pack.id));
        }
        for ground in ["bg.panel", "bg.base"] {
            let g = rgb(&served[ground]);
            let ratio = contrast(dim, g);
            if ratio < 4.5 {
                wrong.push(format!("{}: text.dim on {ground} {ratio:.2}", pack.id));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
