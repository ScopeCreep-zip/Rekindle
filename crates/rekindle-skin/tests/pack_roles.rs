//! Every built-in serves every pack role from its own colours (PR #54
//! items 12b, 12e): the fills, links, muted text and the text on fills a
//! skinned window paints primary buttons, selection, toasts, banners and
//! member actions with never fall back to the registry's base default, and
//! their rendered pairs pass (WCAG 1.4.3 4.5:1 text, 1.4.11 3:1 non-text,
//! D1-D3 danger apart from the accent).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use rekindle_skin::draft::{self, Assets};
use rekindle_skin::import::{walk, ImportError};
use rekindle_skin::registry::{pack_roles, resolve, Base, DefaultValue, Defaults, TokenEntry};
use rekindle_skin::registry::{DIALOG, ENTRIES};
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

/// The roles the import derived for the built-in `id`: its NOTICE's
/// "Derived roles" section (`import::notice::derived`).
fn derived(id: &str) -> Vec<String> {
    let notice = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("builtin")
            .join(format!("{id}.NOTICE")),
    )
    .unwrap();
    notice
        .lines()
        .skip_while(|l| !l.starts_with("Derived roles"))
        .skip(1)
        .take_while(|l| l.starts_with("  "))
        .filter_map(|l| l.trim().split(':').next().map(str::to_owned))
        .collect()
}

/// The built-in `id`'s source as the import read it: without the roles the
/// import derived (pack, body and dialog roles alike). Every pack, built-in
/// or installed, becomes a package through the import, which derives these
/// roles (`registry::resolve` derives no body role at load), so "a package
/// lacking them" is no state a pack can be served in; "a source lacking
/// them" is.
fn stripped(id: &str, t: &BTreeMap<String, TokenValue>) -> BTreeMap<String, TokenValue> {
    let derived = derived(id);
    assert!(!derived.is_empty(), "{id}: no Derived roles in its NOTICE");
    let mut t = t.clone();
    t.retain(|id, _| !derived.contains(id));
    t
}

/// `t` settled as the import settles a source (`import::walk::settle`),
/// built into the built-in `id`'s package with its art.
fn imported(
    id: &str,
    base: Base,
    t: &BTreeMap<String, TokenValue>,
) -> BTreeMap<String, TokenValue> {
    let pack = builtin::PACKS.iter().find(|p| p.id == id).unwrap();
    let mut d = draft::from_package(id, pack.bytes).unwrap();
    // A draft's author is whoever edits it (`draft::from_package` leaves it
    // for them); the pack's own credits carry forward.
    "Test".clone_into(&mut d.author);
    let assets = Assets {
        source: Some(pack.bytes.to_vec()),
        regions: BTreeMap::new(),
    };
    let build = |t: &BTreeMap<String, TokenValue>| {
        let mut d = d.clone();
        d.tokens = t.clone();
        draft::package(&d, &assets)
            .map(|c| c.bytes)
            .map_err(ImportError::Refused)
    };
    let mut t = t.clone();
    let (result, changes) = walk::settle(&mut t, base, build).unwrap();
    assert!(
        matches!(result, walk::WalkResult::Passed(_)),
        "{id}: the stripped source does not settle: {result:?} after {changes:?}"
    );
    t
}

/// The import writes every pack role into the package.
/// Fail-without: Space Cowboy, StealthX and Total Chaos lack `accent.fill`,
/// and every pack lacks `success.fill` and `text.on-fill`.
/// Every built-in's stripped source ([`stripped`]) settled by the import
/// ([`imported`]), once per test process for every test that reads it, the
/// packs settled side by side.
fn settled_sources() -> &'static BTreeMap<&'static str, BTreeMap<String, TokenValue>> {
    static SETTLED: OnceLock<BTreeMap<&'static str, BTreeMap<String, TokenValue>>> =
        OnceLock::new();
    SETTLED.get_or_init(|| {
        std::thread::scope(|scope| {
            let running: Vec<_> = builtin::PACKS
                .iter()
                .map(|pack| {
                    scope.spawn(move || {
                        let (committed, base) = variant_of(pack.id);
                        (
                            pack.id,
                            imported(pack.id, base, &stripped(pack.id, &committed)),
                        )
                    })
                })
                .collect();
            running.into_iter().map(|h| h.join().unwrap()).collect()
        })
    })
}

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
/// are a sentinel changes none of them, as committed and as a source
/// lacking every pack and body role imports.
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
            ("stripped", settled_sources()[pack.id].clone()),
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
/// and as a source lacking every pack and body role imports.
/// Fail-without: a source lacking the roles, its derived roles unwalked, leaves
/// text on its fills under 4.5:1.
#[test]
fn every_builtin_serves_pack_roles_whose_pairs_pass() {
    let mut failing = Vec::new();
    for pack in &builtin::PACKS {
        let (committed, base) = variant_of(pack.id);
        for (what, t) in [
            ("committed", committed.clone()),
            ("stripped", settled_sources()[pack.id].clone()),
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

/// The normal device notice uses the body role. The re-enrolment notice
/// adds the danger class. Muted status text elsewhere must also stay apart
/// from danger, including on Space Cowboy's red palette.
#[test]
fn the_enrolled_notice_is_status_text_apart_from_danger_on_every_builtin() {
    let sheet = include_str!("../../../src/styles/theme/13-bulk-message-delete-mod-selection-.css");
    assert_eq!(
        colour_rule(sheet, ".community-device-notice"),
        "var(--color-xfire-text)"
    );
    assert_eq!(
        colour_rule(
            sheet,
            ".community-device-notice.community-device-needs-reenrol"
        ),
        "var(--color-xfire-danger-text)"
    );
    let mut wrong = Vec::new();
    for pack in &builtin::PACKS {
        let (t, base) = variant_of(pack.id);
        let served = served(ENTRIES, base, &t);
        let body = rgb(&served["text.base"]);
        let danger = rgb(&served["danger.text"]);
        assert_ne!(body, danger, "{}: body text and danger", pack.id);
        for ground in ["bg.base", "bg.dark", "bg.panel"] {
            let ratio = contrast(body, rgb(&served[ground]));
            if ratio < 4.5 {
                wrong.push(format!("{}: text.base on {ground} {ratio:.2}", pack.id));
            }
        }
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

/// The roles beyond the pack roles a skinned window paints its body with
/// (roles slice 2 item 6): grounds, body text, presence, mentions and the
/// danger text.
const BODY_ROLES: [&str; 23] = [
    "text.base",
    "text.primary",
    "bg.base",
    "bg.dark",
    "bg.primary",
    "bg.secondary",
    "bg.tertiary",
    "bg.panel",
    "bg.input",
    "bg.status",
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

/// No body role of a built-in resolves to its registry default: serving
/// each committed pack against a registry whose body-role defaults are a
/// sentinel changes none of them.
#[test]
fn no_body_role_resolves_to_a_registry_default() {
    let sentinel = DefaultValue::Color(0x7f_00_7f_ff);
    let table: Vec<TokenEntry> = ENTRIES
        .iter()
        .map(|e| {
            let mut e = *e;
            if BODY_ROLES.contains(&e.id) {
                e.defaults = Defaults {
                    dark: sentinel,
                    light: sentinel,
                    hc_dark: sentinel,
                    hc_light: sentinel,
                };
            }
            e
        })
        .collect();
    let mut leaks = Vec::new();
    for pack in &builtin::PACKS {
        let (t, base) = variant_of(pack.id);
        let real = served(ENTRIES, base, &t);
        let probe = served(&table, base, &t);
        for id in BODY_ROLES {
            if real[id] != probe[id] {
                leaks.push(format!("{}: {id} = {:?}", pack.id, real[id]));
            }
        }
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
}
