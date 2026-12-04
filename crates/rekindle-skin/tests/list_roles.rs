//! The friends list's roles (critique B12: BL01, BL02, BL03, BL38): the list
//! draws as Xfire's `XfireView` (Symbiosis `MainWindow.xml:132-133`) does,
//! each part in the pack colour that names it, and every pair it draws reads
//! (WCAG 1.4.3) on every built-in.

use std::collections::BTreeMap;

use rekindle_skin::import::{xfire_ini, xfire_xml};
use rekindle_skin::registry::{resolve, Base, ENTRIES};
use rekindle_skin::{access, builtin, manifest, package, tokens};
use rekindle_types::dto::skin::TokenValue;

use xfire_xml::colours::Target;

/// Each Xfire list colour, the rule that draws it and the property.
const XFIRE_VIEW: &[(&str, &str, &str)] = &[
    ("ListBGCG", ".buddy-list", "background"),
    ("ListColorSelectedCG", ".buddy-item-selected", "background"),
    (
        "ListColorSelectedCG",
        ".buddy-group-header-selected",
        "background-color",
    ),
    (
        "ListColorSelectedTextCG",
        ".buddy-item-selected .buddy-name",
        "color",
    ),
    (
        "ListColorSelectedTextCG",
        ".buddy-item-selected .buddy-status-message",
        "color",
    ),
    (
        "ListColorSelectedTextCG",
        ".buddy-group-header-selected",
        "color",
    ),
    ("HeaderTextCG", ".buddy-group-header", "color"),
    ("HeaderTextCG", ".buddy-subgroup-header", "color"),
    (
        "HeaderTextCG",
        ".buddy-list .empty-placeholder-title",
        "color",
    ),
    ("ListFriendTextCG", ".buddy-name", "color"),
    ("ListFriendTextCG", ".buddy-nickname", "color"),
    ("ListFriendTextCG", ".buddy-status-message", "color"),
    (
        "ListFriendTextCG",
        ".buddy-list .empty-placeholder-subtitle",
        "color",
    ),
    ("ListOfflineTextCG", ".buddy-name-offline", "color"),
    ("UserNameCG", ".identity-bar-name", "color"),
];

fn token_of(names: &[(&str, Target)], key: &str) -> Option<&'static str> {
    match names.iter().find(|(n, _)| *n == key).map(|(_, t)| t) {
        Some(Target::Token(id)) => Some(id),
        _ => None,
    }
}

/// Every theme sheet, in cascade (file) order.
fn theme() -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/styles/theme");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}

/// `sheet` with its comments taken out.
fn uncommented(sheet: &str) -> String {
    let mut out = String::new();
    let mut rest = sheet;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        rest = rest[at..]
            .find("*/")
            .map_or("", |end| &rest[at + end + 2..]);
    }
    out.push_str(rest);
    out
}

/// Every value the theme gives `prop` in a rule whose selector list holds
/// `selector`.
fn declared(sheet: &str, selector: &str, prop: &str) -> Vec<String> {
    let at = format!("{prop}:");
    let mut found = Vec::new();
    for block in uncommented(sheet).split('}') {
        let Some((head, body)) = block.rsplit_once('{') else {
            continue;
        };
        let head = head.rsplit(['{', ';']).next().unwrap_or(head);
        if !head.split(',').any(|s| s.trim() == selector) {
            continue;
        }
        found.extend(
            body.split(';')
                .filter_map(|d| d.trim().strip_prefix(at.as_str()))
                .map(|v| v.trim().to_owned()),
        );
    }
    found
}

/// Fail-without: the list sat on the window frame's ground, a selected row
/// was a 30% accent tint under the friend ink, group headings and status
/// lines took the dimmed ink, an empty list the generic empty view's ink,
/// and the user's own name the friends' ink (`UserNameCG` unmapped).
#[test]
fn the_friends_list_paints_each_part_in_its_xfire_role() {
    let sheet = theme();
    let mut wrong = Vec::new();
    for &(key, selector, prop) in XFIRE_VIEW {
        let Some(id) = token_of(xfire_xml::colours::NAMES, key) else {
            wrong.push(format!("{key} maps to no token"));
            continue;
        };
        if xfire_ini::colours::NAMES.iter().any(|(n, _)| *n == key) {
            assert_eq!(Some(id), token_of(xfire_ini::colours::NAMES, key), "{key}");
        }
        let css = ENTRIES.iter().find(|e| e.id == id).unwrap().css;
        let want = format!("var({css})");
        // A forced-colors rule's system colour is not a skin colour.
        let got = declared(&sheet, selector, prop);
        let themed = |v: &&String| v.starts_with("var(--color") || v.starts_with("color-mix");
        if !got.contains(&want) || got.iter().filter(themed).any(|v| *v != want) {
            wrong.push(format!("{selector} {prop}: {got:?}, want {want} ({key})"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn variant_of(id: &str) -> (BTreeMap<String, TokenValue>, Base) {
    let pack = builtin::PACKS.iter().find(|p| p.id == id).unwrap();
    let pkg = package::read(pack.bytes).unwrap();
    let m = manifest::parse(&pkg).unwrap();
    let v = &m.variants[0];
    let t = tokens::parse(&v.tokens, pkg.get(&v.tokens).unwrap()).unwrap();
    (t, Base::of(v.base, v.contrast))
}

/// Every pair the friends list draws passes on every built-in.
#[test]
fn every_friends_list_pair_passes_on_every_builtin() {
    let mut failing = Vec::new();
    for pack in &builtin::PACKS {
        let (t, base) = variant_of(pack.id);
        for m in access::measured(base, &resolve(ENTRIES, base, &t)) {
            let list = m.rule.contains(".buddy-") || m.rule.contains(".identity-bar-name");
            if list && !m.passes() {
                failing.push(format!(
                    "{}: {} {} on {}: {:.2}",
                    pack.id, m.rule, m.fg, m.ground, m.ratio
                ));
            }
        }
    }
    assert!(failing.is_empty(), "{failing:#?}");
}
