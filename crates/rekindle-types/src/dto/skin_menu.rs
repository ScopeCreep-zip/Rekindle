//! Rekindle's items for the engine menus a skin opens (plan SK2-A, lead
//! decision 36; menu audit §4, plan item 14). Menu *items* were engine
//! resources, not pack content (`v3/strings.xml` `XfireMenu` 228,
//! `ToolsMenu` 229, `HelpMenu` 231, `GCActionsMenu` 436): a pack names
//! which [`EngineMenu`] a tile opens, and [`MenuRegistry`] holds Rekindle's
//! items for it, scoped by the window that opens it (Xfire's `RT_MENU`
//! 111 for the buddy list, 1233 for a conversation, 420 for a room;
//! [`super::skin_menu_roles`]). Re-exported from [`super::skin_action`].

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::skin_action::{EngineMenu, PackUrl, SkinAction};
use super::skin_layout::SkinWindow;
pub use super::skin_menu_node::{
    bind, live, MenuLive, MenuNode, MenuNodeBase, MenuRadioOption, MenuTarget, TargetKind,
};
use super::skin_menu_roles::{canonical, menu_for, MenuScope};

/// One item of an engine menu, flat: the tree's commands in order
/// ([`EngineMenuItems::nodes`] is the menu).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MenuItem {
    pub label: String,
    pub run: SkinAction,
    /// A separator above the item.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apart: bool,
    /// A destructive item, drawn as such.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub danger: bool,
}

/// One engine menu: its tree and the same commands flat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EngineMenuItems {
    pub menu: EngineMenu,
    pub items: Vec<MenuItem>,
    pub nodes: Vec<MenuNode>,
}

impl EngineMenuItems {
    fn of(menu: EngineMenu, nodes: Vec<MenuNode>) -> Self {
        Self {
            menu,
            items: flat(&nodes),
            nodes,
        }
    }
}

/// The commands of `nodes` in order, the first after a separator set
/// apart; a cascade's and a radio group's commands inline.
fn flat(nodes: &[MenuNode]) -> Vec<MenuItem> {
    let mut out = Vec::new();
    let mut apart = false;
    for node in nodes {
        let start = out.len();
        match node {
            MenuNode::Separator { .. } => {
                apart = true;
                continue;
            }
            MenuNode::Action { base, run } | MenuNode::Checkbox { base, run, .. } => {
                out.push(MenuItem {
                    label: base.label.clone(),
                    run: run.clone(),
                    apart: false,
                    danger: base.danger,
                });
            }
            MenuNode::RadioGroup { options, .. } => {
                out.extend(options.iter().map(|o| MenuItem {
                    label: o.base.label.clone(),
                    run: o.run.clone(),
                    apart: false,
                    danger: false,
                }));
            }
            MenuNode::Submenu { items, .. } => out.extend(flat(items)),
        }
        if let Some(first) = out.get_mut(start) {
            first.apart = apart && start > 0;
        }
        apart = false;
    }
    out
}

/// Rekindle's items for each engine menu one served shell opens. A chat
/// shell lays both conversation kinds: `group` holds the menus a group
/// conversation shows in place of `menus`' (resource 420 vs 1233).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MenuRegistry {
    pub menus: Vec<EngineMenuItems>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group: Vec<EngineMenuItems>,
}

/// What a shell's own controls already do, so a menu omits their copy
/// (one visible owner per action and window, the pack's control winning).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShellOwns {
    /// The engine menus the shell's controls open.
    pub opens: BTreeSet<EngineMenu>,
    /// The actions its controls run on a press.
    pub runs: Vec<SkinAction>,
}

/// The order duplicates are settled in across one window's menus: the
/// window menu keeps the window's own commands, then the session menu,
/// then the window's commands and help.
const PRIORITY: [EngineMenu; 10] = [
    EngineMenu::Sys,
    EngineMenu::GcSystem,
    EngineMenu::File,
    EngineMenu::Status,
    EngineMenu::CwActions,
    EngineMenu::GcActions,
    EngineMenu::Tool,
    EngineMenu::Help,
    EngineMenu::CwHelp,
    EngineMenu::GcHelp,
];

/// The window scope each window kind serves (a chat shell serves both).
fn scopes(window: SkinWindow) -> (MenuScope, Option<MenuScope>) {
    match window {
        SkinWindow::Main => (MenuScope::Main, None),
        SkinWindow::Chat => (MenuScope::Chat, Some(MenuScope::GroupChat)),
        SkinWindow::Community => (MenuScope::Community, None),
    }
}

impl MenuRegistry {
    /// Rekindle's menus for a window of kind `window` showing the pack
    /// named `pack`, whose own link is `site` (plan SK10: "<pack>'s
    /// website" in Help) and whose controls do `owns`. An item whose
    /// action a pack control runs is omitted, and an action is listed once
    /// per window, in [`PRIORITY`] order over the menus the window opens
    /// (the engine's aliases of one menu, [`canonical`], serve its one tree).
    #[must_use]
    pub fn for_window(
        window: SkinWindow,
        pack: &str,
        site: Option<&PackUrl>,
        owns: &ShellOwns,
    ) -> Self {
        let scoped = |scope: MenuScope| -> Vec<EngineMenuItems> {
            let mut taken: Vec<SkinAction> = owns.runs.clone();
            let mut trees: Vec<(EngineMenu, Vec<MenuNode>)> = Vec::new();
            for &menu in &PRIORITY {
                let menu = canonical(scope, menu);
                if trees.iter().any(|(m, _)| *m == menu) {
                    continue;
                }
                let opened = owns.opens.iter().any(|&o| canonical(scope, o) == menu);
                let nodes = menu_for(scope, menu, pack, site);
                let nodes = if opened {
                    take(nodes, &mut taken)
                } else {
                    take(nodes, &mut owns.runs.clone())
                };
                trees.push((menu, nodes));
            }
            EngineMenu::ALL
                .into_iter()
                .map(|menu| {
                    let canon = canonical(scope, menu);
                    let nodes = trees
                        .iter()
                        .find(|(m, _)| *m == canon)
                        .map(|(_, n)| n.clone())
                        .unwrap_or_default();
                    EngineMenuItems::of(menu, nodes)
                })
                .collect()
        };
        let (shared, group) = scopes(window);
        Self {
            menus: scoped(shared),
            group: group.map(scoped).unwrap_or_default(),
        }
    }

    /// `menu`'s items in a direct conversation or any other window.
    #[must_use]
    pub fn items(&self, menu: EngineMenu) -> &[MenuItem] {
        self.entry(menu).map_or(&[][..], |m| m.items.as_slice())
    }

    /// `menu`'s tree in a direct conversation or any other window.
    #[must_use]
    pub fn nodes(&self, menu: EngineMenu) -> &[MenuNode] {
        self.entry(menu).map_or(&[][..], |m| m.nodes.as_slice())
    }

    /// `menu`'s tree in a group conversation (a chat shell's `group`, the
    /// shared menu where it has none).
    #[must_use]
    pub fn group_nodes(&self, menu: EngineMenu) -> &[MenuNode] {
        self.group
            .iter()
            .find(|m| m.menu == menu)
            .map_or_else(|| self.nodes(menu), |m| m.nodes.as_slice())
    }

    fn entry(&self, menu: EngineMenu) -> Option<&EngineMenuItems> {
        self.menus.iter().find(|m| m.menu == menu)
    }
}

/// `nodes` less every action in `taken`, recording what they keep in it;
/// a cascade left empty goes, and so does a separator with nothing on
/// one side.
fn take(nodes: Vec<MenuNode>, taken: &mut Vec<SkinAction>) -> Vec<MenuNode> {
    let mut kept = Vec::new();
    for node in nodes {
        let node = match node {
            MenuNode::Action { ref run, .. } | MenuNode::Checkbox { ref run, .. } => {
                if taken.contains(run) {
                    continue;
                }
                taken.push(run.clone());
                node
            }
            MenuNode::RadioGroup {
                id,
                label,
                selected,
                options,
                refusal,
            } => {
                let options: Vec<_> = options
                    .into_iter()
                    .filter(|o| !taken.contains(&o.run))
                    .collect();
                taken.extend(options.iter().map(|o| o.run.clone()));
                MenuNode::RadioGroup {
                    id,
                    label,
                    selected,
                    options,
                    refusal,
                }
            }
            MenuNode::Submenu { base, items } => {
                let items = take(items, taken);
                if items
                    .iter()
                    .all(|n| matches!(n, MenuNode::Separator { .. }))
                {
                    continue;
                }
                MenuNode::Submenu { base, items }
            }
            MenuNode::Separator { .. } => node,
        };
        kept.push(node);
    }
    trim_separators(kept)
}

fn trim_separators(nodes: Vec<MenuNode>) -> Vec<MenuNode> {
    let mut out: Vec<MenuNode> = Vec::new();
    for node in nodes {
        let sep = matches!(node, MenuNode::Separator { .. });
        if sep
            && out
                .last()
                .is_none_or(|n| matches!(n, MenuNode::Separator { .. }))
        {
            continue;
        }
        out.push(node);
    }
    if out
        .last()
        .is_some_and(|n| matches!(n, MenuNode::Separator { .. }))
    {
        out.pop();
    }
    out
}

#[cfg(test)]
#[path = "skin_menu_tests.rs"]
mod tests;
