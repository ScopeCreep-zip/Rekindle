//! The ad's own box (plan E7.7; CLAUDE.md "Key Rules": the Rekindle
//! banner takes the place of Xfire's served ad). The shell draws its
//! banner over the node with role `AdArea`, so that role belongs to the
//! pack's ad, the `Class="AdView"` tile, never the frame around it:
//! StealthX's 234x60 `AdView` (`components.xml:638`) is centred in a
//! full-width `AdArea` (`Class="Tile"`, `components.xml:637`), Total
//! Chaos's 236x60 `AdArea` (`Class="AdView"`, `components.xml:359-363`)
//! in its 470 px `AdBar` art. The importer names both tiles' role from
//! their ad names and makes the inner one the frame's part
//! (`roles::role`: the same role inside itself), so the ad is that part.

use rekindle_types::dto::skin::WindowLayout;
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode};

/// Moves the ad role from each frame in `layout`'s tree onto the ad it
/// holds; the frame keeps its art as decor, or is a plain group. A frame
/// with no ad inside stays the ad.
pub fn serve(layout: &mut WindowLayout) {
    if let Some(tree) = layout.tree.as_mut() {
        own_box(&mut tree.root);
        expose_bottom_slot(&mut tree.root);
    }
}

fn own_box(nodes: &mut [SkinNode]) {
    for n in nodes {
        if n.role != NodeRole::AdArea {
            own_box(&mut n.children);
            continue;
        }
        let framed = matches!(n.children.as_slice(), [ad] if ad.role == NodeRole::Part);
        if framed {
            n.children[0].role = NodeRole::AdArea;
            n.role = if n.art.is_some() {
                NodeRole::Decor
            } else {
                NodeRole::Group
            };
        }
    }
}

/// A bottom band can extend behind the list because its background tiles
/// are taller than its ad. Put its payload in the visible part of that
/// band, above the frame backdrop and below controls, keeping the tiles
/// at their original positions and stack level.
fn expose_bottom_slot(root: &mut Vec<SkinNode>) {
    let Some(list_end) = root.iter().find_map(|node| match (&node.role, &node.y) {
        (NodeRole::Views, NodeSpan::Stretch { end, .. }) => Some(i32::from(*end)),
        _ => None,
    }) else {
        return;
    };
    let backdrop = root
        .iter()
        .filter(|node| node.art.is_some())
        .map(|node| node.z)
        .max();
    let Some(backdrop) = backdrop else { return };
    for frame in root.iter_mut() {
        let (
            NodeSpan::Stretch { start, end },
            NodeSpan::Fixed {
                at: Anchor::End(bottom),
                size: height,
            },
            [ad],
        ) = (&frame.x, &frame.y, frame.children.as_slice())
        else {
            continue;
        };
        let NodeSpan::Fixed {
            at: Anchor::Start(top),
            size,
        } = ad.y
        else {
            continue;
        };
        let NodeSpan::Fixed {
            at: Anchor::Centre { before, after, .. },
            ..
        } = ad.x
        else {
            continue;
        };
        if ad.role != NodeRole::AdArea || start != end || before != 0 || after != 0 {
            continue;
        }
        let original_top = i32::from(*bottom) + i32::from(*height) - i32::from(top);
        let visible_top = i32::from(*bottom) + i32::from(size);
        if original_top <= list_end || visible_top > list_end {
            continue;
        }
        let mut ad = frame.children.remove(0);
        ad.y = NodeSpan::Fixed {
            at: Anchor::End(*bottom),
            size,
        };
        ad.z = backdrop.saturating_add(1);
        root.push(ad);
        break;
    }
}
