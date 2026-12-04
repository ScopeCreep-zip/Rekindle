use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_action::{EngineMenu, MenuEntry, SkinAction};
use rekindle_types::dto::skin_tree::{ShellNode, TargetRule};

use super::{stylesheet, tests::shell_node};
use crate::skin_tree::{target, validate::Stack};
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

fn opens_file(node: &ShellNode) -> bool {
    node.triggers
        .iter()
        .any(|trigger| trigger.presses() && trigger.run == SkinAction::Menu(EngineMenu::File))
        || node.children.iter().any(opens_file)
}

fn opens_popup(node: &ShellNode, name: &str) -> bool {
    node.triggers.iter().any(|trigger| {
        trigger.presses()
            && matches!(&trigger.run, SkinAction::LaunchPopup(action) if action.popup == name)
    }) || node.children.iter().any(|child| opens_popup(child, name))
}

#[test]
fn every_builtin_exposes_its_main_menu_from_chrome() {
    for pack in builtin::PACKS {
        let sheet = stylesheet(pack.bytes, ADDRESS).unwrap();
        let main = sheet
            .shells
            .iter()
            .find(|shell| shell.window == SkinWindow::Main && shell.popup.is_none())
            .unwrap();
        let opens_menu_popup = sheet.shells.iter().any(|shell| {
            shell.window == SkinWindow::Main
                && shell.popup.as_ref().is_some_and(|popup| {
                    shell.root.iter().any(opens_file)
                        && main.root.iter().any(|node| opens_popup(node, &popup.name))
                })
        });
        assert!(
            main.root.iter().any(opens_file) || opens_menu_popup,
            "{} has no main menu reachable from its chrome",
            pack.id
        );
        if pack.id == "xslimfire" {
            let badge = shell_node(&main.root, "MenuButton");
            assert!(
                badge.is_some_and(opens_file),
                "xSLIMFIRE's badge has no File menu"
            );
            let package = package::read(pack.bytes).unwrap();
            let manifest = manifest::served(&package).unwrap();
            let layout = &manifest.windows[&SkinWindow::Main];
            let tree = layout.tree.as_ref().unwrap();
            let targets = target::targets(tree, target::window(layout));
            for id in ["MenuButton", "CloseBox", "MinimizeBox"] {
                let hit = targets.iter().find(|target| target.id == id).unwrap();
                assert_eq!(hit.rule, TargetRule::Size, "{id}");
            }
            let stack = Stack::new(&tree.root);
            for trigger in ["FileMenu", "ToolsMenu", "HelpMenu"] {
                assert!(
                    stack.above(trigger, "MainTitleBar"),
                    "{trigger} is behind the title strip"
                );
            }
        }
    }
}
