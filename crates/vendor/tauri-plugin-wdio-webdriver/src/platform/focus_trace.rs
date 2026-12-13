//! Where the page's keyboard focus is, traced at a native key and after an
//! Element Click, so a real-app run that lost a key can be read (defect 157:
//! a community composer's Enter that sent nothing while the other member's
//! post was being applied). An element is described by its tag, its class
//! list and whether it is still in the document, never by its label, value
//! or text: a label can carry a user-chosen name.

use super::executor::PlatformExecutor;
use super::executor_util::extract_string_value;
use tauri::Runtime;

/// A JS function expression describing an element as `tag.class.class`
/// and `connected` or `detached`.
pub(super) const DESCRIBE_JS: &str = "function(e) { \
    if (!e) { return 'none'; } \
    return [e.tagName.toLowerCase()].concat(Array.from(e.classList || [])).join('.') + \
        (e.isConnected ? ' connected' : ' detached'); }";

/// Log the page's focused element (shadow roots followed) before a native
/// `key` goes `down` or up.
pub(super) async fn native_key<R: Runtime, E: PlatformExecutor<R> + ?Sized>(
    exec: &E,
    key: super::NativeKey,
    down: bool,
) {
    let active = super::key_input::deep_active_element_js("activeEl");
    let script = format!("(function() {{ {active} return ({DESCRIBE_JS})(activeEl); }})()");
    if let Ok(Ok(focused)) = exec
        .evaluate_js(&script)
        .await
        .map(|v| extract_string_value(&v))
    {
        tracing::info!(?key, down, %focused, "wdio native key: page focus");
    } else {
        tracing::info!(?key, down, "wdio native key: page focus unreadable");
    }
}

/// Log an Element Click's target and the element focused after it, as the
/// click script describes them.
pub(super) fn clicked(described: &str) {
    tracing::info!(%described, "wdio element click: target -> page focus");
}
