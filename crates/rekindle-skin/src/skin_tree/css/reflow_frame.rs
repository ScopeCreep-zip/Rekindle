//! Pack artwork that remains on the rectangular frame behind semantic flow.

use super::{axis, layers};
use crate::skin_tree::span_css::nested_axis;
use rekindle_types::dto::skin::Insets;
use rekindle_types::dto::skin_tree::{NodeRole, NodeSpan, SkinNode, SkinTree};
use std::{collections::BTreeMap, fmt::Write as _};

fn frame_art(node: &SkinNode) -> bool {
    node.label.is_none() && node.shows_with.is_none()
}

/// Paint the pack's edge bands at their authored anchors. Controls and
/// mounts are laid independently over this inert backdrop.
pub fn rules(
    root: &str,
    tree: &SkinTree,
    at: (i32, i32),
    images: &BTreeMap<String, Vec<u8>>,
    base: &str,
) -> Option<String> {
    let [_, _, width, height] = super::super::titles::laid_window(tree.outsets, at);
    let Insets {
        top,
        right,
        bottom,
        left,
    } = tree.outsets;
    let root = format!("{root} .skin-reflow > .skin-frame");
    let mut out = String::new();
    let mut slot = 0;
    // A full-width, vertically stretched frame band defines the gap
    // between the fixed rows in a stack. Keep all its adjoining rows.
    let (upper, lower) = tree
        .root
        .iter()
        .find_map(|n| match (&n.x, &n.y) {
            (NodeSpan::Stretch { .. }, NodeSpan::Stretch { start, end })
                if n.paint_art().is_some() && frame_art(n) =>
            {
                Some((i32::from(*start), i32::from(*end)))
            }
            _ => None,
        })
        .unwrap_or((0, 0));
    let mut emit = |node: &SkinNode, x: String, y: String| -> Option<()> {
        let Some(art) = node.paint_art().filter(|art| !art.normal.is_empty()) else {
            return Some(());
        };
        if slot == crate::shape::MAX_FRAME_TILES {
            return Some(());
        }
        slot += 1;
        let (main, over) = layers(&art.normal, images, base, "border-box")?;
        let sel = format!("{root} > :nth-child({slot})");
        let _ = writeln!(
            out,
            "  {sel} {{ display: block; {x} {y} z-index: {slot}; {main} }}"
        );
        if let Some(over) = over {
            let _ = writeln!(out, "  {sel}::after {{ {over} }}");
        }
        Some(())
    };
    let mut bands: Vec<_> = tree.root.iter().enumerate().collect();
    bands.sort_by_key(|&(i, n)| (n.z, i));
    for (i, n) in bands {
        if !matches!(
            n.role,
            NodeRole::Decor
                | NodeRole::TitleBar
                | NodeRole::Drag
                | NodeRole::Group
                | NodeRole::MenuBar
                | NodeRole::AdArea
        ) || !frame_art(n)
        {
            continue;
        }
        let (x, w) = n.x.place(width);
        let (y, h) = n.y.place(height);
        // A strip follows one axis and reaches an edge on the other.
        let band_x = matches!(n.x, NodeSpan::Stretch { .. })
            && (y <= 24 || y + h >= height - 24 || y + h <= upper || y >= height - lower);
        let band_y = matches!(n.y, NodeSpan::Stretch { .. }) && (x <= 24 || x + w >= width - 24);
        if !band_x && !band_y {
            continue;
        }
        let prev = &tree.root[..i];
        emit(
            n,
            axis(&n.x, prev, ("left", "right", "width"), false),
            axis(&n.y, prev, ("top", "bottom", "height"), false),
        )?;
        let mut decorations: Vec<_> = n
            .children
            .iter()
            .enumerate()
            // Menu parts can bake menu words into their normal image.
            // The semantic flow already draws those titles with its own labels.
            .filter(|(_, child)| frame_art(child) && child.role == NodeRole::Decor)
            .collect();
        decorations.sort_by_key(|&(j, child)| (child.z, j));
        for (j, child) in decorations {
            let siblings = &n.children[..j];
            emit(
                child,
                nested_axis((&n.x, prev), (&child.x, siblings), ("left", "width")),
                nested_axis((&n.y, prev), (&child.y, siblings), ("top", "height")),
            )?;
        }
    }
    if slot > 0 {
        let _ = writeln!(
            out,
            "  {root} {{ display: block; inset: {top}px {right}px {bottom}px {left}px; }}"
        );
    }
    Some(out)
}
