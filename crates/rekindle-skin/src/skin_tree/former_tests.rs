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
    let mut lost = Vec::new();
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
        // Alloy's `IVButtonHolder` was misread as the InfoView toggle: it is
        // `Class=Tile` art with no trigger (`Chatskin.ini:523-527`).
        if (skin, id) == ("alloy", "IVButtonHolder") {
            assert!(found
                .iter()
                .all(|n| n.role == NodeRole::Decor && n.triggers.is_empty()));
            continue;
        }
        // Combat's `SystemMenu` is art-less (`combat.ini:778`), a focus square
        // at 0,0 with nothing drawn (skc46t): decor; its system menu stays on
        // the drag bar's right-click `ContextMenuSys` (`combat.ini:161`).
        if (skin, id) == ("combat", "SystemMenu") {
            assert!(found
                .iter()
                .all(|n| n.role == NodeRole::Decor && n.triggers.is_empty()));
            assert!(skin_trees
                .iter()
                .any(|t| runs(&t.root, &SkinAction::ContextMenu(EngineMenu::Sys))));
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
}

/// Whether a node of `nodes` (or below) runs `action`.
fn runs(nodes: &[SkinNode], action: &SkinAction) -> bool {
    nodes
        .iter()
        .any(|n| n.triggers.iter().any(|t| &t.run == action) || runs(&n.children, action))
}
