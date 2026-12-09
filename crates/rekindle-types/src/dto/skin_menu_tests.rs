use std::collections::BTreeSet;

use super::{EngineMenu, MenuNode, MenuRegistry, ShellOwns};
use crate::dto::skin_action::{PackUrl, SkinAction};
use crate::dto::skin_layout::SkinWindow;

const WINDOWS: [SkinWindow; 3] = [SkinWindow::Main, SkinWindow::Chat, SkinWindow::Community];

fn every_menu_opened() -> ShellOwns {
    ShellOwns {
        opens: EngineMenu::ALL.into_iter().collect(),
        runs: Vec::new(),
    }
}

fn ids(nodes: &[MenuNode], out: &mut Vec<String>) {
    for node in nodes {
        out.push(node.id().to_owned());
        match node {
            MenuNode::Submenu { items, .. } => ids(items, out),
            MenuNode::RadioGroup { options, .. } => {
                out.extend(options.iter().map(|o| o.base.id.clone()));
            }
            _ => {}
        }
    }
}

/// Every window's trees, both conversation kinds for a chat shell.
fn trees(reg: &MenuRegistry, window: SkinWindow) -> Vec<(EngineMenu, Vec<MenuNode>)> {
    let mut out: Vec<_> = EngineMenu::ALL
        .into_iter()
        .map(|m| (m, reg.nodes(m).to_vec()))
        .collect();
    if window == SkinWindow::Chat {
        out.extend(
            EngineMenu::ALL
                .into_iter()
                .map(|m| (m, reg.group_nodes(m).to_vec())),
        );
    }
    out
}

/// Plan item 14 (d): no engine menu is a gap any more, in any window a
/// pack opens it from, whichever controls the pack draws; every item id is
/// unique in its menu.
#[test]
fn every_engine_menu_has_items_in_every_window() {
    for window in WINDOWS {
        for owns in [ShellOwns::default(), every_menu_opened()] {
            let reg = MenuRegistry::for_window(window, "Pack", None, &owns);
            for menu in EngineMenu::ALL {
                assert_eq!(reg.menus.iter().filter(|m| m.menu == menu).count(), 1);
            }
            for (menu, nodes) in trees(&reg, window) {
                assert!(!nodes.is_empty(), "{window:?} {menu:?} is empty");
                let mut all = Vec::new();
                ids(&nodes, &mut all);
                let unique: BTreeSet<_> = all.iter().collect();
                assert_eq!(unique.len(), all.len(), "{window:?} {menu:?}: {all:?}");
            }
        }
    }
}

fn runs(nodes: &[MenuNode]) -> Vec<SkinAction> {
    nodes
        .iter()
        .flat_map(MenuNode::runs)
        .map(|(_, r)| r.clone())
        .collect()
}

/// One visible owner per action and window: across the menus a window
/// opens, an action is listed once, and never when a pack control runs
/// it (the window buttons' Minimize and Close, the pack's Add Friend).
#[test]
fn a_window_lists_each_action_once_and_never_a_pack_controls() {
    let owned = vec![
        SkinAction::Minimize,
        SkinAction::Close,
        SkinAction::AddFriend,
    ];
    for window in WINDOWS {
        let owns = ShellOwns {
            runs: owned.clone(),
            ..every_menu_opened()
        };
        let reg = MenuRegistry::for_window(window, "Pack", None, &owns);
        for group in [false, true] {
            let mut seen = Vec::new();
            // One per menu: the engine's aliases serve the same tree.
            for menu in [
                EngineMenu::Sys,
                EngineMenu::File,
                EngineMenu::Status,
                EngineMenu::CwActions,
                EngineMenu::Help,
            ] {
                let nodes = if group {
                    reg.group_nodes(menu)
                } else {
                    reg.nodes(menu)
                };
                for run in runs(nodes) {
                    assert!(!owned.contains(&run), "{window:?} {menu:?} repeats {run:?}");
                    assert!(!seen.contains(&run), "{window:?} {menu:?}: {run:?} twice");
                    seen.push(run);
                }
            }
        }
    }
}

fn labels(nodes: &[MenuNode], out: &mut Vec<String>) {
    for node in nodes {
        match node {
            MenuNode::Action { base, .. } | MenuNode::Checkbox { base, .. } => {
                out.push(base.label.clone());
            }
            MenuNode::Submenu { base, items } => {
                out.push(base.label.clone());
                labels(items, out);
            }
            MenuNode::RadioGroup { label, options, .. } => {
                out.push(label.clone());
                out.extend(options.iter().map(|o| o.base.label.clone()));
            }
            MenuNode::Separator { .. } => {}
        }
    }
}

/// The audit's D4: the buddy list's Notifications is one item (the inbox)
/// in one menu, never also a Tools item.
#[test]
fn notifications_is_listed_once_in_the_buddy_list() {
    let reg = MenuRegistry::for_window(SkinWindow::Main, "Pack", None, &every_menu_opened());
    let named: Vec<EngineMenu> = EngineMenu::ALL
        .into_iter()
        .filter(|&m| {
            let mut all = Vec::new();
            labels(reg.nodes(m), &mut all);
            all.iter().any(|l| l.contains("Notification"))
        })
        .collect();
    assert_eq!(named, [EngineMenu::File]);
    assert_ne!(reg.nodes(EngineMenu::Tool), reg.nodes(EngineMenu::File));
}

/// Xfire's resources' shapes: Status is one radio group (207); the
/// buddy list's Tools holds the Skin cascade with a radio group (111); a
/// direct conversation's Actions runs its peer's call (1233); a group's
/// Actions keeps Leave Call and Leave Group apart (420).
#[test]
fn menus_follow_the_recovered_xfire_shapes() {
    let opened = every_menu_opened();
    let main = MenuRegistry::for_window(SkinWindow::Main, "Pack", None, &opened);
    let status = main.nodes(EngineMenu::Status);
    assert!(matches!(status, [MenuNode::RadioGroup { options, .. }] if options.len() == 4));
    let skin = main.nodes(EngineMenu::Tool).iter().find_map(|n| match n {
        MenuNode::Submenu { base, items } if base.label == "Skin" => Some(items),
        _ => None,
    });
    assert!(skin.is_some_and(|items| matches!(items.first(), Some(MenuNode::RadioGroup { .. }))));
    let chat = MenuRegistry::for_window(SkinWindow::Chat, "Pack", None, &opened);
    assert!(runs(chat.nodes(EngineMenu::CwActions)).contains(&SkinAction::HostVoiceChat));
    let group = runs(chat.group_nodes(EngineMenu::CwActions));
    assert!(group.contains(&SkinAction::LeaveGroupVoiceChat));
    assert!(group.contains(&SkinAction::DeleteSelected));
    assert!(!group.contains(&SkinAction::HostVoiceChat));
}

/// Plan SK10: a pack that declares a link gets "<pack>'s website" in Help
/// unless one of its own controls runs that link already.
#[test]
fn a_packs_link_is_in_help_unless_the_pack_draws_it() {
    let site = PackUrl {
        url: "http://www.totalchaos.org.uk/".to_owned(),
    };
    let link = SkinAction::LaunchUrl(site.clone());
    let opened = every_menu_opened();
    let reg = MenuRegistry::for_window(SkinWindow::Main, "Total Chaos", Some(&site), &opened);
    let plain = MenuRegistry::for_window(SkinWindow::Main, "Rekindle", None, &opened);
    let with_link = reg.items(EngineMenu::Help);
    let last = with_link.last().expect("the pack website in Help");
    assert_eq!(last.label, "Total Chaos's website");
    assert_eq!(last.run, link);
    assert_eq!(with_link.len(), plain.items(EngineMenu::Help).len() + 1);
    assert_eq!(
        MenuRegistry::for_window(SkinWindow::Main, "Onyx", None, &opened),
        plain
    );
    let drawn = ShellOwns {
        runs: vec![link.clone()],
        ..opened
    };
    let reg = MenuRegistry::for_window(SkinWindow::Main, "Total Chaos", Some(&site), &drawn);
    assert!(!runs(reg.nodes(EngineMenu::Help)).contains(&link));
}

/// Lead decision 7: only the file menu is renamed ("Xfire" → "Rekindle").
#[test]
fn only_the_file_menu_title_is_renamed() {
    for menu in EngineMenu::ALL {
        assert_eq!(menu.title().renamed(), menu == EngineMenu::File, "{menu:?}");
    }
    assert_eq!(EngineMenu::File.title().ours, "Rekindle");
}
