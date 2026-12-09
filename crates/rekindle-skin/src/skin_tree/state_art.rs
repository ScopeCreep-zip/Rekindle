//! The picture on a legacy TabControl can size the page slot. A fixed,
//! full-slot stack of pages owns the paint, while a smaller or offset
//! child composes with its container (for example an icon on a plate).

use std::collections::BTreeMap;

use rekindle_types::dto::skin::PopupLayout;
use rekindle_types::dto::skin_action::NodeTrigger;
use rekindle_types::dto::skin_tree::{Anchor, NodePieces, NodeSpan, SkinNode, SkinTree};

fn fills(page: &NodeSpan, slot: &NodeSpan) -> bool {
    match page {
        NodeSpan::Stretch { start: 0, end: 0 } => true,
        NodeSpan::Fixed {
            at: Anchor::Start(0),
            size,
        } => {
            matches!(slot, NodeSpan::Fixed { size: fixed, .. } if fixed == size)
        }
        _ => false,
    }
}

/// Resolves state artwork for the imported window and its popup trees.
pub(super) fn assign_imported(tree: &mut SkinTree, popups: &mut BTreeMap<String, PopupLayout>) {
    assign(&mut tree.root, None);
    for popup in popups.values_mut() {
        assign(&mut popup.tree.root, None);
    }
}

pub(crate) fn assign(nodes: &mut [SkinNode], parent: Option<u16>) {
    for node in nodes {
        let group = node.control_group;
        let pages_own_paint = group.is_some()
            && group != parent
            && node
                .children
                .iter()
                .all(|page| fills(&page.x, &node.x) && fills(&page.y, &node.y))
            && node.children.iter().any(|page| page.paint_art().is_some())
            && !node.triggers.iter().any(NodeTrigger::presses);
        if let Some(art) = &mut node.art {
            art.size_only = pages_own_paint && art.states.is_empty();
            if art.size_only {
                // Some voice pages (Alloy's JoinChatButton, for example)
                // draw the control's plate as their only normal art.
                for page in &mut node.children {
                    if page.art.is_none() {
                        let mut plate = art.clone();
                        plate.size_only = false;
                        page.art = Some(plate);
                    }
                }
            }
        }
        assign(&mut node.children, group);
    }
}

/// Two co-visible nodes cannot repeat the same piece set at the same
/// position and phase. Different pieces can compose at the same position,
/// and the same pieces can recur on mutually exclusive pages or views.
pub(super) fn duplicate<'a>(
    boxes: &[(&'a SkinNode, [i32; 4])],
    apart: &super::validate::Apart<'_>,
    images: &BTreeMap<String, Vec<u8>>,
) -> Option<(&'a str, &'a str)> {
    let same = |a: &NodePieces, b: &NodePieces| {
        !a.is_empty()
            && a.len() == b.len()
            && a.iter().all(|(slot, x)| {
                b.get(slot).is_some_and(|y| {
                    x.width == y.width
                        && x.height == y.height
                        && images
                            .get(&x.image)
                            .is_some_and(|bytes| images.get(&y.image) == Some(bytes))
                })
            })
    };
    for (i, (node, area)) in boxes.iter().enumerate() {
        let Some(art) = node.paint_art() else {
            continue;
        };
        if area[2] <= 0 || area[3] <= 0 {
            continue;
        }
        for (other, at) in &boxes[..i] {
            if area == at
                && !apart.apart(&node.id, &other.id)
                && other
                    .paint_art()
                    .is_some_and(|b| same(&art.normal, &b.normal))
            {
                return Some((&node.id, &other.id));
            }
        }
    }
    None
}

#[cfg(test)]
#[path = "state_art_tests.rs"]
mod tests;

/// The piece set `art` draws in `state`, where the pack draws one: a tab's
/// chosen look is its Selected set, else its Down set (Xfire's
/// `PushType=Sticky` tab buttons stay down while their view shows,
/// T11), so the stylesheet's `[data-selected]` rule ([`super::css`]) and
/// the glyph faces measured for that state ([`super::glyph_face`]) read
/// the same art.
pub(crate) fn state_set(
    art: &rekindle_types::dto::skin_tree::NodeArt,
    state: rekindle_types::dto::skin::RegionState,
) -> Option<&NodePieces> {
    use rekindle_types::dto::skin::RegionState;
    art.states.get(&state).or_else(|| {
        (state == RegionState::Selected)
            .then(|| art.states.get(&RegionState::Down))
            .flatten()
    })
}
