//! The slot guard (ADR 0024, plan SK17-2): an app control the shell mounts
//! in a tree node's slot draws no region art where the slot is not the
//! control's own surface.
//!
//! * Reflowed, every slot: the app's controls the slots hold (Send, Call, a
//!   form's buttons) lay as every reflowed control does, the Host's words
//!   over the theme, never a pack bitmap re-sliced to their box (Linux dp48:
//!   Combat's Send; skc46t and B6: the reflowed Symbiosis community's
//!   `community-device-enrol` and `message-input-send-btn`).
//! * Authored, the slot whose pack node is the control's art
//!   ([`SlotKey::ChatSend`]): the pack's own Send is the control and the
//!   shell's button lies transparent over it, so no region image may draw
//!   over the pack's art in any state.
//!
//! A control region is an unlabelled slot whose elements are elements (a
//! labelled slot is a container whose text sits on its children, a
//! pseudo-element slot is scrollbar chrome). Each of its rules, every
//! state, is repeated with the guard context appended to its subject as
//! `:is(<contexts>)`, so the guard matches the same element at the rule's
//! own specificity plus the context's, in `@layer a11y` above the
//! `components` rule: no state, setting or later rule brings the art back
//! (at `cf3061b1d` a hand-written guard at the region's own weight lost to
//! the generated `:disabled` rule that came later).

use std::fmt::Write as _;

use rekindle_types::dto::skin_tree::{NodeRole, SlotKey};

/// The `data-skin-role` the shell writes for `role` (`roleAttr`,
/// `src/components/skin-tree/nodeQueries.ts`): `kind:key`.
fn role_attr(role: NodeRole) -> String {
    let value = serde_json::to_value(role).unwrap_or_default();
    let kind = value.get("kind").and_then(|k| k.as_str()).unwrap_or("");
    match value.get("key").and_then(|k| k.as_str()) {
        Some(key) => format!("{kind}:{key}"),
        None => kind.to_owned(),
    }
}

/// The slots whose pack node is the control the shell mounts there, so
/// the pack's art is drawn and the shell's control draws none of its own.
pub const PACK_DRAWN_SLOTS: [SlotKey; 1] = [SlotKey::ChatSend];

/// The guard's contexts: an element inside one of them takes no region art.
#[must_use]
pub fn contexts() -> Vec<String> {
    // Every slot role's `kind`, whatever its key.
    let slot = role_attr(NodeRole::Slot(SlotKey::ChatArea));
    let prefix = slot.split(':').next().unwrap_or_default();
    let mut out = vec![format!(
        ".skin-reflow [data-skin-node][data-skin-role^=\"{prefix}:\"] *"
    )];
    out.extend(PACK_DRAWN_SLOTS.iter().map(|key| {
        format!(
            ".skin-tree [data-skin-node][data-skin-role=\"{}\"] *",
            role_attr(NodeRole::Slot(*key))
        )
    }));
    out
}

/// `selector` (one complex selector, no pseudo-element) matched only inside
/// a guard context.
#[must_use]
pub fn guarded(selector: &str) -> String {
    format!("{selector}:is({})", contexts().join(", "))
}

/// The guard rules for the control selectors `painted` (each one complex
/// selector) and the backing `::before`s of their text slots `backed` (each
/// `<element>::before`).
pub fn rules(painted: &[String], backed: &[String]) -> String {
    let mut out = String::new();
    if painted.is_empty() {
        return out;
    }
    let list: Vec<String> = painted.iter().map(|s| guarded(s)).collect();
    let _ = write!(
        out,
        "  {} {{\n    border-image: none;\n  }}\n",
        list.join(",\n  ")
    );
    let before: Vec<String> = backed
        .iter()
        .filter_map(|b| b.strip_suffix("::before"))
        .map(|e| format!("{}::before", guarded(e)))
        .collect();
    if !before.is_empty() {
        let _ = write!(
            out,
            "  {} {{\n    content: none;\n  }}\n",
            before.join(",\n  ")
        );
    }
    out
}

#[cfg(test)]
#[path = "slot_guard_tests.rs"]
mod tests;
