//! No control lost its behaviour in the role cut (plan SK2-A3), checked
//! against `goldens/former_behaviour.txt`. Split from [`super::golden_tests`].

use rekindle_types::dto::skin_action::{EngineMenu, SkinAction};
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, SkinTree};

use super::golden_tests::{find_all, main_and_popup_trees};

/// Plan SK2-A3 (design §2.4): the behaviour roles collapsed into
/// `Button`/`MenuTitle`/`Part` + triggers, and no control lost its
/// behaviour. `goldens/former_behaviour.txt` lists every node of the 11
/// built-ins' main trees that had a behaviour role before the cut
/// (`Minimize`, `Close`, `Menu(_)`, `Resize(_)`, `Button(_)`, …, taken from
/// the goldens at `aa6d776cd`); each still carries a pressing trigger (its
/// own or its part's, the pack's wiring), and a former resize grip still
/// resizes. A node the pack moved into a popup the main window launches is
/// searched for there.
#[test]
fn every_former_behaviour_node_keeps_a_trigger() {
    let (mut lost, mut demoted) = (Vec::new(), 0);
    let mut trees: std::collections::BTreeMap<&str, Vec<SkinTree>> =
        std::collections::BTreeMap::new();
    for line in include_str!("goldens/former_behaviour.txt").lines() {
        let mut f = line.split(' ');
        let (skin, id, old) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
        let skin_trees = trees
            .entry(skin)
            .or_insert_with(|| main_and_popup_trees(skin));
        let mut found = Vec::new();
        for tree in skin_trees.iter() {
            find_all(&tree.root, id, &mut found);
        }
        // A node the name table misread as a control, which the role cut
        // serves as pack art with no trigger (Alloy's `IVButtonHolder`, a
        // `Class=Tile` plate, `Chatskin.ini:523-527`; Combat's art-less
        // `SystemMenu`, `combat.ini:778`, a focus square at 0,0, skc46t):
        // decor, and the former behaviour stays on the pack's real control
        // in the same window. The same clause holds every built-in.
        if !found.is_empty() && found.iter().all(|n| is_art_only(n)) {
            demoted += 1;
            if !kept_elsewhere(old, skin_trees) {
                lost.push(format!(
                    "{skin} {id} ({old}): decor, and no other node keeps its behaviour"
                ));
            }
            continue;
        }
        if found.is_empty() {
            lost.push(format!("{skin} {id} ({old}): gone"));
        }
        for n in found {
            // A former grip still resizes: from the pack's own edge where
            // it wires one (Symbiosis's `ResizeGripperTL` runs `ResizeUL`,
            // which the name table had read as bottom-right).
            let grip = !old.starts_with("Resize(") || n.resize_edge().is_some();
            if n.presses().next().is_none() || !grip {
                lost.push(format!(
                    "{skin} {id} ({old}): {:?} {:?}",
                    n.role, n.triggers
                ));
            }
        }
    }
    assert!(lost.is_empty(), "{}", lost.join("\n"));
    assert!(demoted > 0, "no misread control is served as art");
}

/// Whether `n` is pack art with no behaviour: decor without a trigger.
fn is_art_only(n: &SkinNode) -> bool {
    n.role == NodeRole::Decor && n.triggers.is_empty()
}

/// Whether the behaviour the former role `old` named is still run by some
/// node of `trees`: an InfoView toggle by a node launching a popup, a system
/// menu by one opening the engine's system menu (an art-less one's stays on
/// the drag bar's right-click `ContextMenuSys`). No other former role may be
/// served as art.
fn kept_elsewhere(old: &str, trees: &[SkinTree]) -> bool {
    let runs_any =
        |want: &dyn Fn(&SkinAction) -> bool| trees.iter().any(|t| runs_where(&t.root, want));
    match old {
        "InfoToggle" | "SideRailToggle" => runs_any(&|a| matches!(a, SkinAction::LaunchPopup(_))),
        "SystemMenu" => runs_any(&|a| a == &SkinAction::ContextMenu(EngineMenu::Sys)),
        _ => false,
    }
}

/// Whether a node of `nodes` (or below) runs an action `want` accepts.
fn runs_where(nodes: &[SkinNode], want: &dyn Fn(&SkinAction) -> bool) -> bool {
    nodes
        .iter()
        .any(|n| n.triggers.iter().any(|t| want(&t.run)) || runs_where(&n.children, want))
}
