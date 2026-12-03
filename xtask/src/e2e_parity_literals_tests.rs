use std::collections::BTreeSet;

use super::*;

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn hits(src: &str) -> Vec<String> {
    let packs = set(&["symbiosis", "alloy", "onyx", "simple-x"]);
    let kinds = set(&["buddy-list", "chat", "group-chat", "community"]);
    scan(
        &[E2eFile::new("e2e/app/specs/x.e2e.ts", src)],
        &packs,
        &kinds,
    )
}

#[test]
fn derived_packs_and_single_picks_pass() {
    let src = r#"
const PACKS = packsWhere((f) => laysWindow(f, "chat")).map((p) => p.file);
const pack = builtinPacks().find((p) => p.file === "symbiosis");
const m = byPack["alloy"];
const re = /["[\]a-z-]+/g;
const s = "[\"symbiosis\", \"alloy\"]";
const one = ["onyx"];
const kinds: string[] = [];
"#;
    let h = hits(src);
    assert!(h.is_empty(), "{h:?}");
}

#[test]
fn a_literal_pack_list_fails_once_at_its_bracket() {
    let src = "const CASES = [\n  { file: \"alloy\", view: \"servers\" },\n  { file: \"simple-x\", view: [\"servers\"] },\n];";
    let h = hits(src);
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(h[0].starts_with("e2e/app/specs/x.e2e.ts:1"), "{h:?}");
    assert!(h[0].contains("\"alloy\", \"simple-x\""), "{h:?}");
}

#[test]
fn an_inline_pack_list_in_a_loop_fails() {
    let h = hits("for (const file of [\"symbiosis\", \"alloy\"]) {}");
    assert_eq!(h.len(), 1, "{h:?}");
}

#[test]
fn a_literal_window_kind_list_fails() {
    let h = hits("const KINDS = [\"buddy-list\", \"chat\", \"community\"].filter(want);");
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(h[0].contains("window kinds"), "{h:?}");
}

#[test]
fn a_kind_table_keyed_by_window_kind_is_no_list() {
    let src = "const REACH: Record<WindowKind, string> = { \"buddy-list\": \"opened\", chat: \"opened\", \"group-chat\": \"opened\" };";
    let h = hits(src);
    assert!(h.is_empty(), "{h:?}");
}
