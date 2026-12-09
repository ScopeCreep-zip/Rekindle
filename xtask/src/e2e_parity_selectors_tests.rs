use super::*;

const APP: &str = r#"
<div class="skin-tree community-layout" data-skin-node={id} data-testid="send-button" />
el.dataset.skinRole = role;
const cls = `skin-node-${kind}`;
"#;

fn hits(src: &str, allow: &[(&str, &str)]) -> Vec<String> {
    dead_with(
        &[E2eFile::new("e2e/app/x.ts", src)],
        &Corpus::new(APP),
        allow,
    )
}

#[test]
fn a_selector_parses_into_its_names() {
    let mut n = Names::default();
    // A template's `${k}` reads as HOLE in the token's value.
    let sel = r#".skin-tree [data-skin-role="slot:a.b"] > .x-${k} [data-testid='send-button']"#
        .replace("${k}", &HOLE.to_string());
    parse(&sel, &mut n);
    parse("//div[@class='wdio-xpath']", &mut n);
    assert_eq!(n.classes.iter().collect::<Vec<_>>(), ["skin-tree"]);
    assert_eq!(
        n.attrs.iter().collect::<Vec<_>>(),
        ["data-skin-role", "data-testid"]
    );
    assert_eq!(n.testids.iter().collect::<Vec<_>>(), ["send-button"]);
}

#[test]
fn selectors_the_app_defines_pass() {
    let src = r#"
const AREA = ".community-layout";
await browser.$(AREA);
document.querySelectorAll('.skin-tree [data-skin-node][data-skin-role^="view:"]');
await shown(browser, ".skin-node-label");
el.closest('[data-testid="send-button"]');
el.setAttribute("data-clk-target", "");
document.querySelector("[data-clk-target]");
layer.dataset.mutated = "1";
document.querySelector('i[data-mutated="1"]');
const file = "pack.rkskin";
"#;
    let h = hits(src, &[]);
    assert!(h.is_empty(), "{h:?}");
}

#[test]
fn a_renamed_class_attribute_or_testid_fails() {
    let src = r#"
await browser.$(".skin-frame-old");
document.querySelector("[data-skin-view]");
await gone(browser, '[data-testid="old-send"]');
"#;
    let h = hits(src, &[]);
    assert_eq!(h.len(), 3, "{h:?}");
    assert!(h[0].contains("class:skin-frame-old"), "{h:?}");
    assert!(h[1].contains("attr:data-skin-view"), "{h:?}");
    assert!(h[2].contains("testid:old-send"), "{h:?}");
}

#[test]
fn the_allowlist_needs_a_reason_and_goes_stale() {
    let src = "document.querySelector('[data-popper-positioner]');";
    let allow = [("attr:data-popper-positioner", "Kobalte sets it")];
    assert_eq!(hits(src, &allow), Vec::<String>::new());
    let h = hits("", &allow);
    assert!(
        h.iter().any(|x| x.contains("no e2e selector names it")),
        "{h:?}"
    );
    let defined = [("class:skin-tree", "was missing")];
    let h = hits(".", &defined);
    assert!(
        h.iter().any(|x| x.contains("the app defines it now")),
        "{h:?}"
    );
}

/// An app selector is a use, not a definition: when the app only queries
/// `[data-popper-positioner]` (a library writes it), an e2e selector of it is
/// still a hit, and only an ALLOW entry with its reason clears it.
#[test]
fn an_attribute_the_app_only_selects_is_not_defined() {
    let app = Corpus::new(r#"const TRANSIENT = '[role="menu"], [data-popper-positioner]';"#);
    let e2e = [E2eFile::new(
        "e2e/app/x.ts",
        "document.querySelector('[data-popper-positioner]');",
    )];
    let h = dead_with(&e2e, &app, &[]);
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(h[0].contains("attr:data-popper-positioner"), "{h:?}");
}
