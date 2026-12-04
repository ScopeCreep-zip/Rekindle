//! Pack artwork that remains on the rectangular frame behind semantic flow.

use super::{axis, layers};
use rekindle_types::dto::skin::Insets;
use rekindle_types::dto::skin_tree::{NodeRole, NodeSpan, SkinTree};
use std::{collections::BTreeMap, fmt::Write as _};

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
    for (i, n) in tree.root.iter().enumerate() {
        if !matches!(
            n.role,
            NodeRole::Decor | NodeRole::TitleBar | NodeRole::Drag | NodeRole::Group
        ) || n.label.is_some()
            || n.shows_with.is_some()
        {
            continue;
        }
        let Some(art) = n.paint_art().filter(|art| !art.normal.is_empty()) else {
            continue;
        };
        let (x, w) = n.x.place(width);
        let (y, h) = n.y.place(height);
        // A strip follows one axis and reaches an edge on the other.
        let band_x = matches!(n.x, NodeSpan::Stretch { .. }) && (y <= 24 || y + h >= height - 24);
        let band_y = matches!(n.y, NodeSpan::Stretch { .. }) && (x <= 24 || x + w >= width - 24);
        if !band_x && !band_y {
            continue;
        }
        slot += 1;
        let (main, over) = layers(&art.normal, images, base, "border-box")?;
        let prev = &tree.root[..i];
        let sel = format!("{root} > :nth-child({slot})");
        let _ = writeln!(
            out,
            "  {sel} {{ display: block; {} {} z-index: {}; {main} }}",
            axis(&n.x, prev, ("left", "right", "width"), false),
            axis(&n.y, prev, ("top", "bottom", "height"), false),
            n.z
        );
        if let Some(over) = over {
            let _ = writeln!(out, "  {sel}::after {{ {over} }}");
        }
        if slot == crate::shape::MAX_FRAME_TILES {
            break;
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
