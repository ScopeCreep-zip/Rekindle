//! Pack artwork that remains on the rectangular frame behind semantic flow.

use super::{axis, layers};
use crate::regions::css::FRAME_EDGE_MAX;
use crate::skin_tree::span_css::nested_axis;
use rekindle_types::dto::skin::Insets;
use rekindle_types::dto::skin_reflow::ReflowStacks;
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode, SkinTree, SlotKey};
use std::{collections::BTreeMap, fmt::Write as _};

fn frame_art(node: &SkinNode) -> bool {
    node.label.is_none() && node.shows_with.is_none()
}

/// Whether `node` is a whole-window bitmap whose corners are art: laid to
/// every window edge, with piece insets wider than a window edge (an Xfire
/// INI `[OuterFrame]`, Combat's 214/78/113/79), which the authored region
/// rule already refuses as an edge ([`FRAME_EDGE_MAX`]). Kept, its rows
/// painted the pack's console panel across the reflowed list; the window
/// keeps its 1 px border instead, as it does authored. A ground or list
/// backdrop inside the window (StealthX's, Onyx's) is no whole-window frame.
fn corner_art(node: &SkinNode) -> bool {
    let whole = |span: &NodeSpan| matches!(span, NodeSpan::Stretch { start: 0, end: 0 });
    whole(&node.x)
        && whole(&node.y)
        && node.paint_art().is_some_and(|art| {
            crate::skin_tree::pieces::insets(&art.normal)
                .iter()
                .any(|inset| *inset > i32::from(FRAME_EDGE_MAX))
        })
}

/// The stack of the pack's frame rows a kept tile belongs to: the rows
/// wholly above the pack's authored content (its views, its transcript and
/// composer), or wholly below it. A row the content lies on as authored
/// (Alloy's list frame) is its backdrop, as are side strips: none. A tree
/// with no content mount splits its rows at the stretched middle band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stack {
    Head,
    Foot,
}

impl Stack {
    const fn name(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Foot => "foot",
        }
    }
}

/// One tile the compact frame paints, in slot order: the node, the root
/// row it lies in (itself, or the row a decoration sits in) and its stack.
pub(crate) struct Tile<'t> {
    pub node: &'t SkinNode,
    pub row: &'t SkinNode,
    pub stack: Option<Stack>,
    x: String,
    y: String,
}

/// The tiles the compact frame keeps of `tree` laid in window `at`: the
/// pack's edge bands at their authored anchors, each with its decorations,
/// at most [`crate::shape::MAX_FRAME_TILES`].
pub(crate) fn tiles(tree: &SkinTree, at: (i32, i32)) -> Vec<Tile<'_>> {
    let [_, _, width, height] = super::super::titles::laid_window(tree.outsets, at);
    // A full-width, vertically stretched frame band defines the gap
    // between the fixed rows in a stack. Keep all its adjoining rows.
    let (upper, lower) = tree
        .root
        .iter()
        .find_map(|n| match (&n.x, &n.y) {
            (NodeSpan::Stretch { .. }, NodeSpan::Stretch { start, end })
                if n.paint_art().is_some() && frame_art(n) && !corner_art(n) =>
            {
                Some((i32::from(*start), i32::from(*end)))
            }
            _ => None,
        })
        .unwrap_or((0, 0));
    let middle = content(tree, at);
    let mut out = Vec::new();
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
            || corner_art(n)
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
        // A fixed row of a stack; a vertically stretched band is a
        // backdrop or a side strip the flow lies beside.
        let row = band_x && !matches!(n.y, NodeSpan::Stretch { .. });
        let stack = match middle {
            _ if !row => None,
            Some((top, _)) if y + h <= top => Some(Stack::Head),
            Some((_, bottom)) if y >= bottom => Some(Stack::Foot),
            Some(_) => None,
            None if y + h <= upper || (y < height - lower && y <= 24) => Some(Stack::Head),
            None => Some(Stack::Foot),
        };
        let prev = &tree.root[..i];
        out.push(Tile {
            node: n,
            row: n,
            stack,
            x: axis(&n.x, prev, ("left", "right", "width"), false),
            y: axis(&n.y, prev, ("top", "bottom", "height"), false),
        });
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
            out.push(Tile {
                node: child,
                row: n,
                stack,
                x: nested_axis((&n.x, prev), (&child.x, siblings), ("left", "width")),
                y: nested_axis((&n.y, prev), (&child.y, siblings), ("top", "height")),
            });
        }
    }
    out.retain(|t| t.node.paint_art().is_some_and(|art| !art.normal.is_empty()));
    out.truncate(crate::shape::MAX_FRAME_TILES);
    out
}

/// Keep the edge trim and stretch the backdrop between the surviving bands.
/// Fixed advertising and oversized artwork give up their space when the
/// same semantic controls need a tighter layout.
pub(crate) fn tight_tiles(tree: &SkinTree, at: (i32, i32)) -> Vec<Tile<'_>> {
    const TRIM: i32 = 52;
    let top = tree.outsets.top;
    let bottom = tree.outsets.bottom;
    tiles(tree, at)
        .into_iter()
        .filter_map(|mut t| {
            if t.row.role == NodeRole::AdArea {
                return None;
            }
            t.stack = match &t.row.y {
                NodeSpan::Stretch { .. } => {
                    if std::ptr::eq(t.node, t.row) {
                        t.y = format!(
                            "top: max(0px, calc(var(--reflow-head, 0px) - {top}px)); \
                             bottom: max(0px, calc(var(--reflow-foot, 0px) - {bottom}px));"
                        );
                    }
                    None
                }
                NodeSpan::Fixed {
                    at: Anchor::Start(offset),
                    size,
                } if i32::from(*offset) + i32::from(*size) <= TRIM => Some(Stack::Head),
                NodeSpan::Fixed {
                    at: Anchor::End(offset),
                    size,
                } if i32::from(*offset) + i32::from(*size) <= TRIM => Some(Stack::Foot),
                _ => return None,
            };
            Some(t)
        })
        .collect()
}

/// The block extent (top, bottom) of the pack's authored content in `at`,
/// in its frame's coordinates: its views, transcript and composer mounts.
fn content(tree: &SkinTree, at: (i32, i32)) -> Option<(i32, i32)> {
    let top = i32::from(tree.outsets.top);
    tree.boxes(at.0, at.1)
        .into_iter()
        .filter(|(n, _)| {
            matches!(
                n.role,
                NodeRole::Views
                    | NodeRole::Slot(SlotKey::ChatArea | SlotKey::ChatEdit | SlotKey::ChatSend)
            )
        })
        .map(|(_, b)| (b[1] - top, b[1] + b[3] - top))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// How far the kept stacks reach into a window `window` (width, height)
/// wearing `tree`: the head stack's bottom from the window's top edge and
/// the foot stack's top from its bottom edge, outsets included, each row
/// laid by its own anchor; `None` when no kept tile is in a stack.
pub(crate) fn extents(
    tree: &SkinTree,
    kept: &[Tile<'_>],
    window: (i32, i32),
) -> Option<ReflowStacks> {
    let [_, top, _, height] = super::super::titles::laid_window(tree.outsets, window);
    let bottom = window.1 - top - height;
    let px = |v: i32| u16::try_from(v.max(0)).unwrap_or(u16::MAX);
    let (mut head, mut foot) = (None, None);
    for t in kept {
        let (y, h) = t.row.y.place(height);
        match t.stack {
            Some(Stack::Head) => head = head.max(Some(top + y + h)),
            Some(Stack::Foot) => foot = foot.max(Some(height - y + bottom)),
            None => {}
        }
    }
    (head.is_some() || foot.is_some()).then(|| ReflowStacks {
        head: px(head.unwrap_or(0)),
        foot: px(foot.unwrap_or(0)),
    })
}

/// [`extents`] of the tiles the compact frame keeps of `tree` in `at`, the
/// window its rules are laid in: what the flow lays its head sections
/// within, its content between and its actions within.
pub(crate) fn stacks(tree: &SkinTree, at: (i32, i32)) -> Option<ReflowStacks> {
    extents(tree, &tiles(tree, at), at)
}

/// Paint the pack's edge bands at their authored anchors. Controls and
/// mounts are laid independently over this inert backdrop; each tile in a
/// stack carries it (`--reflow-stack`), for the shell's fault checks.
pub fn rules(
    root: &str,
    tree: &SkinTree,
    at: (i32, i32),
    images: &BTreeMap<String, Vec<u8>>,
    base: &str,
) -> Option<String> {
    let Insets {
        top,
        right,
        bottom,
        left,
    } = tree.outsets;
    let root = format!("{root} .skin-reflow > .skin-frame");
    let mut out = String::new();
    for (density, kept) in [
        (":not(.skin-reflow[data-reflow-tight] *)", tiles(tree, at)),
        (
            ":is(.skin-reflow[data-reflow-tight] *)",
            tight_tiles(tree, at),
        ),
    ] {
        write_tiles(&mut out, &root, density, &kept, images, base)?;
        if !kept.is_empty() {
            let _ = writeln!(
                out,
                "  {root}{density} {{ display: block; inset: {top}px {right}px {bottom}px {left}px; }}"
            );
        }
    }
    Some(out)
}

fn write_tiles(
    out: &mut String,
    root: &str,
    density: &str,
    kept: &[Tile<'_>],
    images: &BTreeMap<String, Vec<u8>>,
    base: &str,
) -> Option<()> {
    for (i, t) in kept.iter().enumerate() {
        let Some(art) = t.node.paint_art() else {
            continue;
        };
        let slot = i + 1;
        let (main, over) = layers(&art.normal, images, base, "border-box", [0; 4])?;
        let sel = format!("{root} > :nth-child({slot}){density}");
        let stack = t
            .stack
            .map_or(String::new(), |s| format!(" --reflow-stack: {};", s.name()));
        let _ = writeln!(
            out,
            "  {sel} {{ display: block; {} {} z-index: {slot};{stack} {main} }}",
            t.x, t.y
        );
        if let Some(over) = over {
            let _ = writeln!(out, "  {sel}::after {{ {over} }}");
        }
    }
    Some(())
}

#[cfg(test)]
#[path = "reflow_frame_tests.rs"]
mod tests;
