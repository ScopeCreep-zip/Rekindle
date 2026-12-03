//! The resize grips a pack names (plan SK2-A4): the edge a grip's key
//! spells, from a closed table, and the import refusal of a grip whose edge
//! is outside it. Split from [`super::roles`], which reads the grip's role.

use rekindle_types::dto::skin_action::NodeTrigger;
use rekindle_types::dto::skin_tree::Edge;

use super::roles::key;

/// The edge part of a grip's key (`MainResizeGripperBL`, `ResizeUp`,
/// `GripperTopLeft`, `BRGripper`), `None` for a key that names no grip.
pub(super) fn grip(k: &str) -> Option<&str> {
    k.strip_prefix("mainresizegripper")
        .or_else(|| k.strip_prefix("popupresizegripper"))
        // The info popup's grip: Classic's `InfoInfoResizeRight` on its
        // `InfoResizeRight` tile (`xfirepopups.xml`, `ResizeR`,
        // `xfirecomponents.xml:1862-1870`); its `InfoGripperTR`/`BR` are
        // corner art ([`super::roles`]).
        .or_else(|| k.strip_prefix("infoinforesize"))
        .or_else(|| k.strip_prefix("inforesize"))
        .or_else(|| k.strip_prefix("resizegripper"))
        .or_else(|| k.strip_prefix("resize"))
        .or_else(|| k.strip_prefix("gripper"))
        .or_else(|| k.strip_suffix("gripper"))
}

/// The closed table of edge spellings the packs use (Symbiosis's
/// `MainResizeGripperBL`/`TL`/`TR`/`L`/`R` and popup `PopupResizeGripperR`
/// (Symbiosis `Popups.xml:16`), Classic's `ResizeUp`, XGlow's `[ResizeTop]`): an edge outside it is an import error
/// ([`check_grip`]), never a guessed corner.
pub(super) fn edge(rest: &str) -> Option<Edge> {
    Some(match rest {
        "up" | "top" | "t" => Edge::Top,
        "down" | "bottom" | "b" => Edge::Bottom,
        "left" | "l" => Edge::Left,
        "right" | "r" => Edge::Right,
        "topleft" | "tl" | "ul" => Edge::TopLeft,
        "topright" | "tr" | "ur" => Edge::TopRight,
        "bottomleft" | "bl" => Edge::BottomLeft,
        "bottomright" | "br" => Edge::BottomRight,
        _ => return None,
    })
}

/// Refuses a tile the pack wires no pressing trigger on whose name or
/// component is a grip with an edge outside [`edge`]'s table (plan SK2-A4:
/// the old `_ => BottomRight` default misread five Symbiosis grips). A
/// grip the pack wires itself (XGlow's `[Gripper]`, Combat's
/// `[ResizeUlbr]`: `Action.lbtndown=ResizeBR`) needs no edge from its
/// name. A tile holding tiles is their container, not a grip: Xfire's
/// grip is the tile its `Resize<edge>` press runs on (`ResizeT`/`B`/`L`/
/// `R`/`UL`/`UR`/`BL`/`BR`, [`super::triggers`]), and StreamEngine's
/// `[ResizeTile]` and WoW TBC's `[Resize]` are `Class=Tile
/// events=Transparent` holders of their grip windows (`chat.ini:223-231`,
/// `Chat.ini:420-428`), which take no press themselves (SKC4).
///
/// # Errors
/// The refusal, naming the tile and the grip's key.
pub fn check_grip(
    name: &str,
    component: Option<&str>,
    children: &[String],
    triggers: &[NodeTrigger],
) -> Result<(), String> {
    if !children.is_empty() || triggers.iter().any(NodeTrigger::presses) {
        return Ok(());
    }
    [Some(name), component]
        .into_iter()
        .flatten()
        .map(key)
        .find(|k| grip(k).is_some_and(|rest| edge(rest).is_none()))
        .map_or(Ok(()), |k| Err(format!("{name}: grip {k}: unknown edge")))
}
