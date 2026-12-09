use super::Written;

fn has(text: &str, name: &str) -> bool {
    Written::scan(text).has(name)
}

#[test]
fn jsx_attributes_are_writes() {
    assert!(has(r#"<div data-row-id={id} class="r">"#, "data-row-id"));
    assert!(has(r#"<li data-kind="dm">"#, "data-kind"));
    assert!(has("<div data-skin-on>", "data-skin-on"));
    assert!(has("<div\n  data-open\n  class=\"x\"\n/>", "data-open"));
    assert!(has("<div data-open {...rest} />", "data-open"));
    assert!(has("<div data-open />", "data-open"));
}

#[test]
fn object_keys_and_attribute_calls_are_writes() {
    assert!(has(r#"const props = { "data-pane": pane };"#, "data-pane"));
    assert!(has(
        r#"const props = { ["data-pane"]: pane };"#,
        "data-pane"
    ));
    assert!(has(
        r#"const props = { get "data-skin-node"() { return n.id; } };"#,
        "data-skin-node"
    ));
    assert!(has(r#"el.setAttribute("data-shown", "1");"#, "data-shown"));
    assert!(has("el.toggleAttribute('data-busy', on);", "data-busy"));
    assert!(has("el.dataset.skinWindow = name;", "data-skin-window"));
}

#[test]
fn built_names_count_through_a_written_prefix() {
    let w = Written::scan("el.setAttribute(`data-pack-${role}`, v);");
    assert!(w.has("data-pack-title"));
    assert!(!w.has("data-pack-"));
}

/// The rule's point: naming an attribute in a selector, reading it, or
/// mentioning it in prose does not define it.
#[test]
fn selectors_reads_and_prose_are_not_writes() {
    let text = r#"
        const TRANSIENT = '[role="menu"], [data-popper-positioner], .toast';
        el.closest("[data-row-id]");
        document.querySelector('.f [data-skin-node="Logo"]');
        let sel = format!("{root} [data-skin-node=\"{}\"]", n);
        if (el.dataset.kind === "dm") {}
        if (el.dataset.kind == "dm") {}
        el.hasAttribute("data-open");
        el.removeAttribute("data-busy");
        const x = el.getAttribute("data-skin-node");
        const y = attrs["data-row-id"];
        // sets data-shown on the row once the view is visible
        .app-frame[data-skin-window="main"] .x {}
    "#;
    let w = Written::scan(text);
    for name in [
        "data-popper-positioner",
        "data-row-id",
        "data-skin-node",
        "data-kind",
        "data-open",
        "data-busy",
        "data-shown",
        "data-skin-window",
    ] {
        assert!(!w.has(name), "{name} counted as written");
    }
}
