//! The slot guard (ADR 0024, plan SK17-2): an app control the shell lays
//! where it is not the control's own surface draws no region art.
//!
//! * Reflowed, every control: the app's controls (Send, Call, a form's
//!   buttons) lay as every reflowed control does, the Host's words over the
//!   theme, never a pack bitmap re-sliced to their box (Linux dp48:
//!   Combat's Send; skc46t, B6 and dom48b: the reflowed Symbiosis
//!   community's `community-device-enrol`, whose "4 fill" border image and
//!   backing drew its label twice, and `message-input-send-btn`).
//! * Authored, the slot whose pack node is the control's art
//!   ([`SlotKey::ChatSend`]): the pack's own Send is the control and the
//!   shell's button lies transparent over it, so no region image may draw
//!   over the pack's art in any state.
//!
//! A control region is an unlabelled slot whose elements are elements (a
//! labelled slot is a container whose text sits on its children, a
//! pseudo-element slot is scrollbar chrome). The guard does not repeat the
//! control rules (at `8a2427789` a selector copy per rule matched none of
//! the flagged elements on Linux, dom48b): it sets every image property a
//! control region's rules read, each state and its reduced-motion still, to
//! `none`, and its text backing to `transparent`, on the guard's context
//! elements. The pack's values are set on the window's root (`scope`), so
//! inside a context every `var()` of those rules resolves to nothing,
//! whatever rule, state or specificity reads it.

use std::fmt::Write as _;

use rekindle_types::dto::skin_tree::{NodeRole, SlotKey};

use super::{backing_property, property, still_property};
use crate::regions::slots::RegionSlot;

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

/// The guard's contexts: inside one of them, a control region's image
/// properties are `none`.
#[must_use]
pub fn contexts() -> Vec<String> {
    let mut out = vec![".skin-reflow".to_owned()];
    out.extend(PACK_DRAWN_SLOTS.iter().map(|key| {
        format!(
            ".skin-tree [data-skin-node][data-skin-role=\"{}\"]",
            role_attr(NodeRole::Slot(*key))
        )
    }));
    out
}

/// Every image property `slot`'s rules read: its normal image, each state's,
/// and each one's reduced-motion still.
#[must_use]
pub fn image_properties(slot: &RegionSlot) -> Vec<String> {
    std::iter::once(None)
        .chain(slot.states.iter().copied().map(Some))
        .flat_map(|state| [property(slot.id, state), still_property(slot.id, state)])
        .collect()
}

/// The guard rule for the control regions `controls`: their image
/// properties `none` and their text backings `transparent` on every context.
pub fn rules(controls: &[&RegionSlot]) -> String {
    let mut decls = String::new();
    for slot in controls {
        for p in image_properties(slot) {
            let _ = writeln!(decls, "    {p}: none;");
        }
        if !slot.text.is_empty() {
            let _ = writeln!(decls, "    {}: transparent;", backing_property(slot.id));
        }
    }
    if decls.is_empty() {
        return String::new();
    }
    format!("  {} {{\n{decls}  }}\n", contexts().join(",\n  "))
}

#[cfg(test)]
#[path = "slot_guard_tests.rs"]
mod tests;
