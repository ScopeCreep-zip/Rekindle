//! A small control's target box (plan SK7, WCAG 2.2 SC 2.5.8): the rule
//! the Host measured it by and the box it serves. Re-exported by
//! [`super::skin_tree`], whose [`super::skin_tree::SkinNode`] carries it.

use serde::{Deserialize, Serialize};

/// How a node's served target meets WCAG 2.5.8 (plan SK7): `Size`, its
/// target box is at least 24 x 24 px; `Spacing`, a neighbour left no room
/// for 24 px, but the 24 px circle centred on its box meets no other target
/// and no other undersized target's circle (the criterion's spacing
/// exception); `Short`, neither holds (the pack lays its neighbours too
/// close): a pack-layout finding, served with the box the node could grow
/// to. `Frame`: a window-drag area ([`super::skin_tree::SkinNode::drag_area`]), served its
/// pointer area with the holes cut over the controls it meets but no 2.5.8
/// rule (plan SK11 lead decision): the criterion's targets are controls,
/// and a title bar or a window's ground is no control (no OS sets a
/// minimum for it). A resize grip is a control and takes the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetRule {
    Size,
    Spacing,
    Short,
    Frame,
}

/// The target box the Host serves a small interactive node (plan SK7, WCAG
/// 2.5.8): its box grown about its art to 24 x 24 px (clamped to the
/// window, stopped at its neighbours' targets), its art drawn at its own
/// size inside. Measured at the window's served minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NodeTarget {
    /// The target box `[x, y, w, h]`, `x` and `y` from the art box's
    /// top-left (never positive).
    #[serde(rename = "box")]
    pub area: [i32; 4],
    /// The art's rect `[x, y, w, h]` inside the target box.
    pub art: [i32; 4],
    pub rule: TargetRule,
}
