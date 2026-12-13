//! The compact frame's kept stacks (ADR 0024): what the Host serves the
//! flow is where the kept rows lie, in every built-in window with a tree.

use super::{extents, tight_tiles, tiles};
use crate::{builtin, manifest, package};

/// Every built-in window with a tree serves its kept stacks' reach, and
/// the kept rows lie exactly there at the window's reflow floor, squeezed
/// between it and the authored height, and stretched past it (Linux #83:
/// Total Chaos's buddy list at 368 x 555 laid its friends heading on the
/// MenuBar crossbar and its actions over the BottomBar).
#[test]
fn served_stacks_are_the_kept_rows_extents_at_every_size() {
    for pack in builtin::PACKS {
        let checked = crate::validate::run(pack.bytes).unwrap();
        let sheet = crate::serve::stylesheet(&checked.bytes, &checked.address()).unwrap();
        let p = package::read(&checked.bytes).unwrap();
        let m = manifest::served(&p).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.reflow.is_some()) {
            let layout = &m.windows[&shell.window];
            let tree = layout.tree.as_ref().unwrap();
            let at = crate::skin_tree::target::window(layout);
            let kept = if shell.reflow.as_ref().is_some_and(|r| r.tight) {
                tight_tiles(tree, at)
            } else {
                tiles(tree, at)
            };
            let served = shell.reflow.as_ref().and_then(|r| r.stacks);
            let floor = (i32::from(shell.floor_width), i32::from(shell.floor_height));
            let authored = i32::from(shell.min_height);
            for size in [
                floor,
                (floor.0, i32::midpoint(floor.1, authored)),
                (floor.0, authored * 3 / 2),
            ] {
                assert_eq!(
                    served,
                    extents(tree, &kept, size),
                    "{} {:?} at {size:?}",
                    pack.id,
                    shell.window
                );
            }
            if kept.iter().any(|t| t.stack.is_some()) {
                assert!(
                    served.is_some(),
                    "{} {:?} serves no stacks",
                    pack.id,
                    shell.window
                );
            }
        }
    }
}

/// Total Chaos's buddy list keeps its title, ad and menu rows above its
/// stretched content band (181 px) and its bottom bar below it (61 px).
#[test]
fn total_chaos_buddy_list_stacks_are_its_menu_and_bottom_bars() {
    let (_, b) = builtin::find("builtin:total-chaos").unwrap();
    let p = package::read(b.bytes).unwrap();
    let m = manifest::served(&p).unwrap();
    let layout = &m.windows[&rekindle_types::dto::skin::SkinWindow::Main];
    let tree = layout.tree.as_ref().unwrap();
    let at = crate::skin_tree::target::window(layout);
    let stacks = super::stacks(tree, at).unwrap();
    assert_eq!((stacks.head, stacks.foot), (181, 61));
}

/// No pack's compact frame keeps a whole-window tile whose corners are art
/// (laid to every edge, insets past [`FRAME_EDGE_MAX`]): Combat's
/// `OuterFrame` painted its console panel and bars across the reflowed list.
#[test]
fn no_kept_frame_tile_is_corner_art() {
    use crate::regions::css::FRAME_EDGE_MAX;
    use rekindle_types::dto::skin_tree::NodeSpan;
    for pack in builtin::PACKS {
        let p = package::read(pack.bytes).unwrap();
        let m = manifest::served(&p).unwrap();
        for (window, layout) in &m.windows {
            let Some(tree) = layout.tree.as_ref() else {
                continue;
            };
            let at = crate::skin_tree::target::window(layout);
            for t in tiles(tree, at).iter().chain(tight_tiles(tree, at).iter()) {
                let whole =
                    |span: &NodeSpan| matches!(span, NodeSpan::Stretch { start: 0, end: 0 });
                if !(whole(&t.node.x) && whole(&t.node.y)) {
                    continue;
                }
                let Some(art) = t.node.paint_art() else {
                    continue;
                };
                let insets = crate::skin_tree::pieces::insets(&art.normal);
                assert!(
                    insets.iter().all(|i| *i <= i32::from(FRAME_EDGE_MAX)),
                    "{} {window:?} keeps {} with insets {insets:?}",
                    pack.id,
                    t.node.id
                );
            }
        }
    }
}
