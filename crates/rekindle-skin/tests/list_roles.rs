//! The friends list's, the InfoView's, the transcript's and the rosters'
//! roles (critique B12: BL01, BL02, BL03, BL38; IV01, IV09, IV10; H03, H07;
//! G03, CO02): the list draws as Xfire's `XfireView`
//! (Symbiosis `MainWindow.xml:132-133`) does and the Infoview as its
//! `InfoView` (`InfoViewBG`, `InfoViewText`, `InfoViewFriendText`,
//! `InfoViewOfflineText`, `InfoViewHyperlink`) and the transcript as its
//! chat view (its ground and each side's name, words and links), and a
//! roster as its group-chat user list (`GroupChatWindow.xml:40-41`), each part in the pack colour
//! that names it, and every pair they draw reads (WCAG 1.4.3) on every
//! built-in.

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

/// Each Xfire InfoView colour (the XML packs' `CG` spelling and the INI
/// and v3 packs' bare one), the rule that draws it and the property.
const INFO_VIEW: &[(&str, &str, &str)] = &[
    (
        "InfoViewBGCG",
        "[data-skin-role=\"infoView\"] > .skin-tree-view-content",
        "background-color",
    ),
    (
        "InfoViewBG",
        "[data-skin-role=\"infoView\"] > .skin-tree-view-content",
        "background-color",
    ),
    ("InfoViewTextCG", ".infoview-section-title", "color"),
    ("InfoViewText", ".infoview-section-title", "color"),
    ("InfoViewText", ".infoview-text", "color"),
    ("InfoViewText", ".infoview-meta", "color"),
    ("InfoViewText", ".activity-feed-text", "color"),
    ("InfoViewFriendText", ".infoview-friend", "color"),
    ("InfoViewOfflineText", ".infoview-offline", "color"),
    ("InfoViewHyperlink", ".infoview-link", "color"),
];

/// Each Xfire chat view colour (the XML, INI and v3 spellings), the rule
/// that draws it and the property.
const CHAT_VIEW: &[(&str, &str, &str)] = &[
    ("ChatViewBGCG", ".chat-message-area", "background"),
    ("ChatViewCG", ".chat-message-area", "background"),
    ("ChatBGCG", ".chat-message-area", "background"),
    ("ChatPersonalNameCG", ".chat-message-sender-self", "color"),
    ("ChatPersonalCG", ".chat-message-sender-self", "color"),
    ("ChatOtherNameCG", ".chat-message-sender-other", "color"),
    ("ChatOtherCG", ".chat-message-sender-other", "color"),
    (
        "ChatPersonalTextCG",
        ".chat-message-own .chat-message-body",
        "color",
    ),
    ("ChatOtherTextCG", ".chat-message-body", "color"),
    (
        "ChatPersonalHyperLinkCG",
        ".chat-message-own .message-link-preview-title",
        "color",
    ),
    (
        "ChatOtherHyperLinkCG",
        ".message-link-preview-title",
        "color",
    ),
];

/// Each colour of Xfire's group-chat user list, the rule of a roster (a
/// community's members, a group chat's) that draws it and the property.
const USER_LIST: &[(&str, &str, &str)] = &[
    ("InfoViewBGCG", ".member-list", "background"),
    ("InfoViewBGCG", ".group-chat-members", "background"),
    ("InfoViewTextCG", ".member-name", "color"),
    ("InfoViewTextCG", ".member-custom-status", "color"),
    ("InfoViewTextCG", ".group-chat-member", "color"),
    ("HeaderTextCG", ".member-group-header", "color"),
    ("HeaderTextCG", ".member-list-header", "color"),
    (
        "ListColorSelectedCG",
        ".member-item[data-expanded]",
        "background",
    ),
    (
        "ListColorSelectedTextCG",
        ".member-item[data-expanded] .member-name",
        "color",
    ),
];

/// The colour tables of the three Xfire importers.
const TABLES: [&[(&str, Target)]; 3] = [
    xfire_xml::colours::NAMES,
    xfire_ini::colours::NAMES,
    xfire_xml::v3::NAMES,
];

fn token_of(names: &[(&str, Target)], key: &str) -> Option<&'static str> {
    match names.iter().find(|(n, _)| *n == key).map(|(_, t)| t) {
        Some(Target::Token(id)) => Some(id),
        _ => None,
    }
}

/// Every theme sheet, in cascade (file) order, then the skin tree's.
fn theme() -> String {
    let styles = concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/styles");
    let dir = format!("{styles}/theme");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    files.push(format!("{styles}/skin-tree.css").into());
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
        let mut parens = 0;
        let mut selectors = head.split(|ch| match ch {
            '(' => {
                parens += 1;
                false
            }
            ')' => {
                parens -= 1;
                false
            }
            ',' => parens == 0,
            _ => false,
        });
        if !selectors.any(|s| s.trim() == selector) {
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
    let wrong = unpainted(XFIRE_VIEW);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Fail-without: the Infoview took the ground every other panel shares
/// (`bg.secondary`), the window's text and dimmed inks and the global link,
/// and named friends in its body ink; the importers left the InfoView's
/// text, friend, offline and link colours unmapped (v3 sent its hyperlink
/// to the global link).
#[test]
fn the_infoview_paints_each_part_in_its_xfire_role() {
    let wrong = unpainted(INFO_VIEW);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Fail-without: every importer left each side's name, words and links
/// unmapped (`NoRole`), both sides drew in the window's text and dimmed
/// inks, and the transcript took the ground its toolbar and every other
/// panel share (`bg.panel`).
#[test]
fn the_transcript_paints_each_side_in_its_xfire_role() {
    let wrong = unpainted(CHAT_VIEW);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Fail-without: a community's member list sat on the window ground in
/// the inherited and dimmed inks with no selected ground, and a group
/// chat's roster drew in the dimmed ink on its header's backing.
#[test]
fn the_rosters_paint_each_part_in_the_user_lists_role() {
    let wrong = unpainted(USER_LIST);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Each row of `table` whose colour no importer maps to a token, or whose
/// rule does not paint that token.
fn unpainted(table: &[(&str, &str, &str)]) -> Vec<String> {
    let sheet = theme();
    let mut wrong = Vec::new();
    for &(key, selector, prop) in table {
        let ids: Vec<_> = TABLES
            .iter()
            .filter(|t| t.iter().any(|(n, _)| *n == key))
            .map(|t| token_of(t, key))
            .collect();
        let Some(Some(id)) = ids.first().copied() else {
            wrong.push(format!("{key} maps to no token"));
            continue;
        };
        if ids.iter().any(|i| *i != Some(id)) {
            wrong.push(format!("{key}: the importers disagree: {ids:?}"));
            continue;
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
    wrong
}

fn variant_of(id: &str) -> (BTreeMap<String, TokenValue>, Base) {
    let pack = builtin::PACKS.iter().find(|p| p.id == id).unwrap();
    let pkg = package::read(pack.bytes).unwrap();
    let m = manifest::parse(&pkg).unwrap();
    let v = &m.variants[0];
    let t = tokens::parse(&v.tokens, pkg.get(&v.tokens).unwrap()).unwrap();
    (t, Base::of(v.base, v.contrast))
}

/// Every pair the friends list, the Infoview and the transcript draw passes
/// on every built-in.
#[test]
fn every_list_infoview_and_transcript_pair_passes_on_every_builtin() {
    let mut failing = Vec::new();
    for pack in &builtin::PACKS {
        let (t, base) = variant_of(pack.id);
        for m in access::measured(base, &resolve(ENTRIES, base, &t)) {
            let list = [
                ".buddy-",
                ".identity-bar-name",
                ".infoview",
                ".activity-feed",
                ".chat-message",
                ".message-link-preview-title",
                ".member-",
                ".group-chat-member",
            ]
            .iter()
            .any(|r| m.rule.contains(r));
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
