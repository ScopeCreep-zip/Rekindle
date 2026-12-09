//! The served menus' owners, names and art (plan item 14 (a), (e), F3).

use std::collections::BTreeSet;

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_action::{EngineMenu, MenuRegistry, PackUrl, SkinAction};
use rekindle_types::dto::skin_menu::MenuNode;
use rekindle_types::dto::skin_tree::{NodeRole, ShellNode};

use super::{pack_link, stylesheet};
use crate::{builtin, manifest, package, validate};

/// Design §2.6 and plan item 14: a pressed menu's items come from the
/// served shell, so every shell a built-in serves carries Rekindle's menus
/// for its window kind, with the pack's own controls' actions left out
/// (plan SK10: "<pack>'s website" in Help when the pack declares a link and
/// draws no control for it), and every menu one of its controls opens has
/// items.
#[test]
fn a_served_shell_carries_its_windows_menus() {
    let mut linked = BTreeSet::new();
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let m = manifest::served(&package::read(&c.bytes).unwrap()).unwrap();
        let link = pack_link(&m);
        if let Some(site) = &link {
            linked.insert(pack.id);
            assert!(
                !crate::skin_tree::brand::is_xfire_url(&site.url),
                "{}",
                pack.id
            );
            if pack.id == "total-chaos" {
                assert_eq!(site.url, "http://www.totalchaos.org.uk/");
            }
        }
        let sheet = stylesheet(&c.bytes, &c.address()).unwrap();
        assert!(!sheet.shells.is_empty(), "{}", pack.id);
        for shell in &sheet.shells {
            let owns = crate::skin_tree::owners::owns(&shell.root);
            let want = MenuRegistry::for_window(shell.window, &m.name, link.as_ref(), &owns);
            assert_eq!(shell.menus, want, "{} {:?}", pack.id, shell.window);
            for menu in &owns.opens {
                assert!(
                    !shell.menus.nodes(*menu).is_empty(),
                    "{} {:?} opens an empty {menu:?}",
                    pack.id,
                    shell.window
                );
            }
            let site = shell
                .menus
                .items(EngineMenu::Help)
                .iter()
                .find_map(|i| match &i.run {
                    SkinAction::LaunchUrl(u) => Some((i.label.clone(), u.url.clone())),
                    _ => None,
                });
            if let Some((label, url)) = site {
                assert_eq!(label, format!("{}'s website", m.name));
                assert!(!crate::skin_tree::brand::is_xfire_url(&url), "{}", pack.id);
                assert!(
                    !owns.runs.contains(&SkinAction::LaunchUrl(PackUrl { url })),
                    "{}: Help repeats the pack's own link",
                    pack.id
                );
            }
        }
    }
    assert_eq!(linked, BTreeSet::from(["spacecowboy", "total-chaos"]));
}

#[test]
fn every_builtin_serves_cascades_for_its_main_menus() {
    for pack in builtin::PACKS {
        let address = blake3::hash(pack.bytes).to_hex().to_string();
        let sheet = stylesheet(pack.bytes, &address).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.window == SkinWindow::Main) {
            for (menu, expected) in [
                (EngineMenu::File, &["Friends", "Communities", "Account"][..]),
                (EngineMenu::Tool, &["Preferences", "Skin"][..]),
            ] {
                let cascades: Vec<_> = shell
                    .menus
                    .nodes(menu)
                    .iter()
                    .filter_map(|node| match node {
                        MenuNode::Submenu { base, items } => {
                            assert!(!items.is_empty(), "{}", base.label);
                            Some(base.label.as_str())
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(cascades, expected, "{} {menu:?}", pack.id);
            }
        }
    }
}

/// The audit's naming defects: a buddy list's close box never runs (and
/// so is never named) Minimize, and no two popup launchers in a window
/// share a name, over every built-in.
#[test]
fn close_closes_and_popup_launchers_are_named_apart() {
    fn walk<'a>(nodes: &'a [ShellNode], out: &mut Vec<&'a ShellNode>) {
        for n in nodes {
            out.push(n);
            walk(&n.children, out);
        }
    }
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let sheet = stylesheet(&c.bytes, &c.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let mut all = Vec::new();
            walk(&shell.root, &mut all);
            let presses = |n: &ShellNode| -> Vec<SkinAction> {
                n.triggers
                    .iter()
                    .filter(|t| t.presses())
                    .map(|t| t.run.clone())
                    .collect()
            };
            if shell.window == SkinWindow::Main {
                let minimizers = all
                    .iter()
                    .filter(|n| presses(n).contains(&SkinAction::Minimize))
                    .count();
                assert!(minimizers <= 1, "{}: {minimizers} Minimize boxes", pack.id);
            }
            let launchers: Vec<&ShellNode> = all
                .iter()
                .copied()
                .filter(|n| {
                    presses(n)
                        .iter()
                        .any(|r| matches!(r, SkinAction::LaunchPopup(_)))
                })
                .collect();
            let names: BTreeSet<Option<&str>> =
                launchers.iter().map(|n| n.name.as_deref()).collect();
            let popups: BTreeSet<String> = launchers
                .iter()
                .flat_map(|n| presses(n))
                .filter_map(|r| match r {
                    SkinAction::LaunchPopup(p) => Some(p.popup),
                    _ => None,
                })
                .collect();
            if popups.len() > 1 {
                assert_eq!(names.len(), popups.len(), "{} {:?}", pack.id, shell.window);
                assert!(!names.contains(&None), "{} {:?}", pack.id, shell.window);
            }
        }
    }
}

/// Finding F3: an open menu's title keeps its pressed art. Every built-in
/// whose menu titles (or their parts) carry Down art serves that art on
/// `:is(:active, [data-expanded], [data-expanded] *)`, never on `:active`
/// alone, so the shell's open trigger (`data-expanded`) shows it.
#[test]
fn an_open_menus_title_shows_its_pressed_art() {
    use rekindle_types::dto::skin::RegionState;
    use rekindle_types::dto::skin_tree::SkinNode;
    fn down_titles(nodes: &[SkinNode], under_title: bool, out: &mut usize) {
        for n in nodes {
            let title = under_title || n.role == NodeRole::MenuTitle;
            if title
                && n.paint_art()
                    .is_some_and(|a| a.states.contains_key(&RegionState::Down))
            {
                *out += 1;
            }
            down_titles(&n.children, title, out);
        }
    }
    let mut packs = 0;
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let m = manifest::served(&package::read(&c.bytes).unwrap()).unwrap();
        let mut titles = 0;
        for layout in m.windows.values() {
            if let Some(tree) = &layout.tree {
                down_titles(&tree.root, false, &mut titles);
            }
        }
        if titles == 0 {
            continue;
        }
        packs += 1;
        let sheet = stylesheet(&c.bytes, &c.address()).unwrap();
        assert!(
            sheet.css.contains(crate::skin_tree::css::DOWN),
            "{}: {titles} menu titles with pressed art, none shown while open",
            pack.id
        );
    }
    assert!(packs > 0, "no built-in has pressed menu-title art");
}

/// Plan item 14 (e): every built-in serves the menu art roles the shell's
/// menus read: the three marks always, and the panel, highlight and
/// separator images wherever the pack draws that role.
#[test]
fn every_built_in_serves_its_menu_art_roles() {
    let mut highlighted = 0;
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let sheet = stylesheet(&c.bytes, &c.address()).unwrap();
        for mark in [
            "--skin-menu-check-mark:",
            "--skin-menu-radio-mark:",
            "--skin-menu-arrow-mark:",
        ] {
            assert!(sheet.css.contains(mark), "{}: {mark}", pack.id);
        }
        if let Some(at) = sheet.css.find("--skin-menu-highlight-image: url(\"") {
            highlighted += 1;
            let url = &sheet.css[at..];
            assert!(url.contains(&c.address()), "{}: {url:.80}", pack.id);
        }
    }
    assert!(highlighted > 0, "no built-in's menu titles serve hover art");
}
