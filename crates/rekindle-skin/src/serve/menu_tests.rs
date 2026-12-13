use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_action::{EngineMenu, MenuEntry, SkinAction};
use rekindle_types::dto::skin_tree::{SkinNode, SkinTree};

use super::stylesheet;
use crate::import::control_layers::{blocks, control, strip};
use crate::skin_tree::{
    popup, target,
    validate::{Apart, Stack},
};
use crate::{builtin, manifest, package};

const ADDRESS: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn every_builtin_serves_cascades_for_its_main_menus() {
    for pack in builtin::PACKS {
        let sheet = stylesheet(pack.bytes, ADDRESS).unwrap();
        for shell in &sheet.shells {
            for (menu, expected) in [
                (EngineMenu::File, &["Friends", "Communities", "Account"][..]),
                (EngineMenu::Tool, &["Preferences", "Skin"][..]),
            ] {
                let cascades: Vec<_> = shell
                    .menus
                    .items(menu)
                    .iter()
                    .filter_map(|entry| match entry {
                        MenuEntry::Submenu(submenu) => {
                            assert!(!submenu.items.is_empty(), "{}", submenu.label);
                            Some(submenu.label.as_str())
                        }
                        MenuEntry::Action(_) => None,
                    })
                    .collect();
                assert_eq!(cascades, expected, "{} {menu:?}", pack.id);
            }
        }
    }
}

fn ancestors(nodes: &[SkinNode], id: &str) -> Vec<String> {
    for node in nodes {
        if node.id == id {
            return vec![node.id.clone()];
        }
        let mut path = ancestors(&node.children, id);
        if !path.is_empty() {
            path.push(node.id.clone());
            return path;
        }
    }
    Vec::new()
}

fn obstructions(tree: &SkinTree, at: (i32, i32)) -> Vec<(&SkinNode, &SkinNode)> {
    let stack = Stack::new(&tree.root);
    let apart = Apart::new(&tree.root);
    let boxes: Vec<_> = tree
        .boxes(at.0, at.1)
        .into_iter()
        .filter(|(_, area)| area[2] > 0 && area[3] > 0)
        .collect();
    let targets = target::targets(tree, at);
    let grips = target::grips(tree, at, &targets);
    // Passive decoration passes pointer events through. If a drag area
    // has holes, check the whole target against its remaining press area.
    let mut covered = Vec::new();
    for (node, area) in boxes.iter().filter(|(n, _)| control(n)) {
        let path = ancestors(&tree.root, &node.id);
        let area = targets
            .iter()
            .find(|t| t.id == node.id)
            .map_or(*area, |t| t.area);
        for (other, rect) in boxes.iter().filter(|(n, _)| strip(n)) {
            if !path.contains(&other.id)
                && stack.above(&other.id, &node.id)
                && !apart.apart(&other.id, &node.id)
                && blocks(area, *rect, grips.iter().find(|g| g.laid.id == other.id))
            {
                covered.push((*node, *other));
            }
        }
    }
    covered
}

fn reachable(tree: &SkinTree, at: (i32, i32), accepts: impl Fn(&SkinAction) -> bool) -> bool {
    let covered = obstructions(tree, at);
    tree.boxes(at.0, at.1).into_iter().any(|(node, rect)| {
        node.presses().any(|trigger| accepts(&trigger.run))
            && rect[2] > 0
            && rect[3] > 0
            && !covered.iter().any(|(other, _)| node.id == other.id)
    })
}

#[test]
fn every_builtin_exposes_its_main_menu_from_chrome() {
    for pack in builtin::PACKS {
        let package = package::read(pack.bytes).unwrap();
        let manifest = manifest::served(&package).unwrap();
        let main = &manifest.windows[&SkinWindow::Main];
        let tree = main.tree.as_ref().unwrap();
        let at = target::window(main);
        let file = |action: &SkinAction| *action == SkinAction::Menu(EngineMenu::File);
        let via_popup = main.popups.iter().any(|(name, popup)| {
            reachable(
                &popup.tree,
                target::window(&popup::frame(popup, main.min_height)),
                file,
            ) && reachable(
                tree,
                at,
                |action| matches!(action, SkinAction::LaunchPopup(link) if link.popup == *name),
            )
        });
        assert!(
            reachable(tree, at, file) || via_popup,
            "{} has no main menu reachable from its chrome",
            pack.id
        );
    }
}

#[test]
fn no_interactive_control_lies_under_a_strip_in_any_builtin_window() {
    let mut covered = Vec::new();
    for pack in builtin::PACKS {
        let package = package::read(pack.bytes).unwrap();
        let manifest = manifest::served(&package).unwrap();
        for (window, layout) in &manifest.windows {
            let trees = layout
                .tree
                .iter()
                .map(|tree| ("", tree, [target::window(layout), (1200, 900)]));
            let popups = layout.popups.iter().map(|(name, popup)| {
                let sizes = [layout.min_height, 900]
                    .map(|height| target::window(&popup::frame(popup, height)));
                (name.as_str(), &popup.tree, sizes)
            });
            for (name, tree, sizes) in trees.chain(popups) {
                for at in sizes {
                    for (node, strip) in obstructions(tree, at) {
                        covered.push(format!(
                            "{} {window:?} {name} at {at:?}: {} under {}",
                            pack.id, node.id, strip.id
                        ));
                    }
                }
            }
        }
    }
    assert!(covered.is_empty(), "{}", covered.join("\n"));
}
