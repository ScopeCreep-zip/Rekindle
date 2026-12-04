//! What each role draws in a reflowed window and what each pack component
//! is, checked over every built-in (Linux skc46t): a menu title draws the
//! menu's words, a group drawing nothing is omitted, a pack's info pane is
//! its class, and an art-less system menu is no target.

use std::collections::BTreeMap;

use rekindle_types::dto::skin_reflow::ReflowShow;
use rekindle_types::dto::skin_tree::{NodeRole, ShellNode};

use super::tests::index;
use crate::{builtin, serve, validate};

/// Every served window shell of every built-in, with its pack's id.
fn shells() -> Vec<(&'static str, rekindle_types::dto::skin_tree::SkinShell)> {
    builtin::PACKS
        .iter()
        .flat_map(|pack| {
            let canonical = validate::run(pack.bytes).unwrap();
            let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
            sheet.shells.into_iter().map(move |s| (pack.id, s))
        })
        .collect()
}

/// Whether `n` or a node under it is drawn in `shows`.
fn draws(n: &ShellNode, shows: &BTreeMap<&str, ReflowShow>) -> bool {
    shows.get(n.id.as_str()) != Some(&ReflowShow::None)
        && (shows.get(n.id.as_str()) != Some(&ReflowShow::Group)
            || n.children.iter().any(|c| draws(c, shows)))
}

/// Simple X's `XfireMenuText` drew the Rekindle mark beside its `Logo`'s,
/// one doubled mark in flow; and Total Chaos's community `TabButtonArea`,
/// every row of it empty there, laid as a 0 x 0 box. A menu title is drawn
/// as the menu's words ("Rekindle" where Xfire's read "Xfire", with no
/// second mark), and no group is served whose subtree draws nothing.
#[test]
fn menu_titles_draw_words_and_no_group_draws_nothing() {
    let (mut titles, mut omitted, mut marked) = (0, 0, 0);
    for (pack, shell) in shells() {
        let Some(flow) = &shell.reflow else { continue };
        let shows: BTreeMap<&str, ReflowShow> =
            flow.nodes.iter().map(|r| (r.id.as_str(), r.show)).collect();
        let mut by_id = BTreeMap::new();
        index(&shell.root, &mut by_id);
        for r in &flow.nodes {
            let n = by_id[r.id.as_str()];
            if n.role == NodeRole::MenuTitle {
                titles += 1;
                assert_eq!(
                    r.show,
                    ReflowShow::Text,
                    "{pack} {:?} {}",
                    shell.window,
                    r.id
                );
                assert!(r.glyph.is_none(), "{pack} {:?} {}", shell.window, r.id);
                // It is served words: the label's, whatever glyph the label
                // carries for the authored layout (Linux crit49: Simple X's
                // `XfireMenuText`, "Rekindle", drew its mark in flow); the
                // shell draws a Text node's words alone (`drawnLabel`).
                let words = n.label.as_ref().map(|l| l.text.as_str());
                assert!(
                    r.label.as_deref().is_some_and(|w| !w.trim().is_empty())
                        && words.is_none_or(|w| r.label.as_deref() == Some(w)),
                    "{pack} {:?} {}: served {:?}, label {words:?}",
                    shell.window,
                    r.id,
                    r.label
                );
                marked += usize::from(n.label.as_ref().is_some_and(|l| l.glyph.is_some()));
            }
            if r.show == ReflowShow::Group {
                assert!(
                    n.children.iter().any(|c| draws(c, &shows)),
                    "{pack} {:?} {} is a group drawing nothing",
                    shell.window,
                    r.id
                );
            }
            omitted += usize::from(r.show == ReflowShow::None && !n.children.is_empty());
        }
    }
    assert!(titles >= 20, "{titles} menu titles");
    assert!(marked > 0, "no menu title is served with the Rekindle mark");
    assert!(omitted > 0, "no group drawing nothing is omitted");
}

/// Symbiosis's chat popup pane (`ChatInfoViewContent`, `Class="InfoView"`)
/// was imported by its name as a "chat" button: the popup an empty frame
/// whose pane started a chat. Every popup that holds a pane by class holds
/// an InfoView, and no pane runs an action.
#[test]
fn every_info_pane_is_an_info_view() {
    let mut panes = 0;
    for (pack, shell) in shells() {
        let Some(popup) = &shell.popup else { continue };
        let mut by_id = BTreeMap::new();
        index(&shell.root, &mut by_id);
        for (id, n) in by_id {
            if id.ends_with("InfoContent") || id == "InfoView" {
                panes += 1;
                assert_eq!(n.role, NodeRole::InfoView, "{pack} {} {id}", popup.name);
                assert!(n.triggers.is_empty(), "{pack} {} {id}", popup.name);
            }
        }
    }
    assert!(panes >= 4, "{panes} info panes");
}

/// Combat's art-less `[SystemMenu]` (`Class=Menu`, `combat.ini:778-784`)
/// was a 24 x 24 button at 0,0 drawing nothing: a focus square in the
/// corner. In every built-in's every window and popup, a system menu with
/// no art is no control and its window keeps the engine's system menu on
/// another node (the drag bar's right-click); one with art opens it.
#[test]
fn an_art_less_system_menu_is_no_control() {
    use rekindle_types::dto::skin_action::{EngineMenu, SkinAction};
    let sys = SkinAction::ContextMenu(EngineMenu::Sys);
    let (mut artless, mut drawn) = (0, 0);
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let frames = serve::frames(&canonical.bytes, &canonical.address()).unwrap();
        for frame in &frames {
            let Some(tree) = frame.layout.tree.as_ref() else {
                continue;
            };
            let boxes = tree.boxes(400, 700);
            let runs_sys = boxes
                .iter()
                .any(|(n, _)| n.triggers.iter().any(|t| t.run == sys));
            for (n, _) in &boxes {
                if !n.id.eq_ignore_ascii_case("SystemMenu") {
                    continue;
                }
                let at = format!("{} {:?} {}", pack.id, frame.window, n.id);
                // A part is a press region over the art its owner draws
                // (Classic's chat `SystemMenu` over its logo): it opens the menu.
                if n.role == NodeRole::Part {
                    drawn += 1;
                    assert!(n.presses().next().is_some(), "{at}: {:?}", n.triggers);
                } else if n.art.is_none() {
                    artless += 1;
                    assert_eq!(n.role, NodeRole::Decor, "{at}");
                    assert!(n.presses().next().is_none(), "{at}: {:?}", n.triggers);
                    assert!(runs_sys, "{at}: no node opens the system menu");
                } else {
                    drawn += 1;
                    assert!(n.triggers.iter().any(|t| t.run == sys), "{at}");
                }
            }
        }
    }
    assert!(
        artless > 0,
        "{artless} art-less system menus, {drawn} drawn"
    );
}

/// xSLIMFIRE's main `CloseBox` runs `AppMinimize` (`xSLIMFIREmainwindow.xml:4-5`), and the
/// reflowed window drew the same bar for it as for `MinimizeBox` (skc46t). In every reflowed
/// window, no two window controls draw the same sign.
#[test]
fn no_two_window_controls_draw_one_sign() {
    use rekindle_types::dto::skin_tree::NodeGlyph as G;
    let mut signs = 0;
    for (pack, shell) in shells() {
        let Some(flow) = &shell.reflow else { continue };
        let mut seen: BTreeMap<String, &str> = BTreeMap::new();
        for r in &flow.nodes {
            let Some(g) = r.glyph else { continue };
            if !matches!(g, G::WindowClose | G::WindowMinimize | G::WindowMaximize) {
                continue;
            }
            signs += 1;
            let key = format!("{g:?}");
            if let Some(other) = seen.insert(key, r.id.as_str()) {
                panic!("{pack} {:?}: {other} and {} draw {g:?}", shell.window, r.id);
            }
        }
    }
    assert!(signs > 0);
}
