/// Linux crit49 T7: a script `focus()` with no user input makes WebKit match
/// `:focus-visible` (the page cannot tell it from keyboard focus), so every
/// control a spec clicked kept a focus ring at rest that a real click never
/// paints. The click focuses without the ring (HTML `FocusOptions`
/// `focusVisible: false`).
#[test]
fn a_click_focuses_its_element_without_a_focus_ring() {
    let script = super::click_script("__wdio_el");
    assert!(
        script.contains("el.focus({ focusVisible: false })"),
        "{script}"
    );
    assert!(!script.contains("el.focus();"), "{script}");
    assert!(script.contains("el.click();"), "{script}");
}
