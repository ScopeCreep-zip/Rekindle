//! One visible owner per action in a served window (plan item 14, menu
//! audit §4): what the shell's own controls do ([`owns`]), so the menus
//! omit their copy, and the two naming rules that keep each control's name
//! its own: the buddy list's close box closes (hides to the tray, as
//! Xfire's did) rather than repeating Minimize ([`close_closes`]), and a
//! popup launcher is named for what its popup holds ([`name_launchers`]).

use std::collections::BTreeMap;

use rekindle_types::dto::skin_action::{ShellOwns, SkinAction};
use rekindle_types::dto::skin_layout::PopupLayout;
use rekindle_types::dto::skin_tree::{NodeRole, ShellNode, SkinNode};

use super::roles::key;

/// Whether `k` names a window's close box (`CloseBox`, Onyx's `Close`,
/// `ButtonClose`): the chat table's own close names
/// (`chat_roles::by_key`).
pub(crate) fn close_box(k: &str) -> bool {
    matches!(
        k,
        "close" | "closebox" | "buttonclose" | "closebutton" | "chatclose" | "closechatbox"
    )
}

/// A buddy list's close box runs Close, never Minimize: six packs wire
/// their `CloseBox`/`Close` with the engine's `AppMinimize` (Xfire's
/// buddy list hid to the tray), so beside the minimize box it repeated
/// Minimize and was named so. Rekindle's buddy-list Close is that hide.
pub(crate) fn close_closes(nodes: &mut [ShellNode]) {
    for node in nodes {
        if close_box(&key(&node.id)) {
            for trigger in &mut node.triggers {
                if trigger.presses() && trigger.run == SkinAction::Minimize {
                    trigger.run = SkinAction::Close;
                }
            }
        }
        close_closes(&mut node.children);
    }
}

/// What a popup holds, for its launcher's name.
fn holds(nodes: &[SkinNode], role: fn(NodeRole) -> bool) -> bool {
    nodes
        .iter()
        .any(|n| role(n.role) || holds(&n.children, role))
}

/// Each popup launcher's name from its popup's contents: "Show menus"
/// for one holding menu titles (StealthX's `MenuButton` → `MainMenuPopup`),
/// "Show info" for one holding the InfoView (its `InfoViewButton`), so
/// two launchers never share the generic "Launch popup".
pub(crate) fn name_launchers(nodes: &mut [ShellNode], popups: &BTreeMap<String, PopupLayout>) {
    for node in nodes {
        let launched = node.triggers.iter().find_map(|t| match &t.run {
            SkinAction::LaunchPopup(p) if t.presses() => Some(p.popup.clone()),
            _ => None,
        });
        if let Some(popup) = launched.and_then(|p| popups.get(&p)) {
            let root = &popup.tree.root;
            if holds(root, |r| r == NodeRole::MenuTitle) {
                node.name = Some("Show menus".to_owned());
            } else if holds(root, |r| r == NodeRole::InfoView) {
                node.name = Some("Show info".to_owned());
            }
        }
        name_launchers(&mut node.children, popups);
    }
}

/// What the shell's controls do: the engine menus they open (on any
/// pointer gesture) and the actions they run on a press.
#[must_use]
pub fn owns(nodes: &[ShellNode]) -> ShellOwns {
    fn walk(nodes: &[ShellNode], out: &mut ShellOwns) {
        for node in nodes {
            for trigger in &node.triggers {
                match &trigger.run {
                    SkinAction::Menu(m) | SkinAction::ContextMenu(m) if trigger.on.pointer() => {
                        out.opens.insert(*m);
                    }
                    run if trigger.presses() && !out.runs.contains(run) => {
                        out.runs.push(run.clone());
                    }
                    _ => {}
                }
            }
            walk(&node.children, out);
        }
    }
    let mut out = ShellOwns::default();
    walk(nodes, &mut out);
    out
}
