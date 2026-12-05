//! Accessible names for a shell's engine menus, including art-only
//! triggers and the press part of a text-and-menu assembly.

use rekindle_types::dto::skin_action::{EngineMenu, NodeTrigger, SkinAction};
use rekindle_types::dto::skin_tree::{NodeLabel, NodeRole, ShellNode};

fn menu(trigger: &NodeTrigger) -> Option<EngineMenu> {
    match trigger.run {
        SkinAction::Menu(menu) | SkinAction::ContextMenu(menu) => Some(menu),
        _ => None,
    }
}

fn name(menu: EngineMenu) -> &'static str {
    match menu {
        EngineMenu::Sys | EngineMenu::GcSystem => "Window menu",
        _ => menu.title().ours,
    }
}

pub(crate) fn title_name(id: &str, menu: EngineMenu) -> &'static str {
    // Symbiosis's chat Actions artwork opens MenuTool
    // (Components/Common.xml:289-301).
    if menu == EngineMenu::Tool && id.eq_ignore_ascii_case("ActionsMenu") {
        "Actions"
    } else {
        menu.title().ours
    }
}

/// `words`, led by the trigger's own visible label where they do not
/// already hold it (WCAG 2.5.3 label in name): Onyx's, SpaceCowboy's and
/// Total Chaos's logos show "Rekindle" and open the window menu, so they are
/// "Rekindle window menu", not "Window menu".
fn named(label: Option<&NodeLabel>, words: &str) -> String {
    match label
        .map(|label| label.text.trim())
        .filter(|text| !text.is_empty())
    {
        Some(text) if !words.to_lowercase().contains(&text.to_lowercase()) => {
            let mut rest = words.chars();
            let lower = rest
                .next()
                .map(|first| first.to_lowercase().chain(rest).collect::<String>())
                .unwrap_or_default();
            format!("{text} {lower}")
        }
        _ => words.to_owned(),
    }
}

fn bind(nodes: &mut [ShellNode], parent_title: Option<(EngineMenu, &str)>) {
    for node in nodes {
        let title = (node.role == NodeRole::MenuTitle)
            .then(|| {
                node.triggers
                    .iter()
                    .chain(
                        node.children
                            .iter()
                            .filter(|child| child.role == NodeRole::Part)
                            .flat_map(|child| &child.triggers),
                    )
                    .filter(|trigger| trigger.presses())
                    .find_map(menu)
            })
            .flatten()
            .map(|menu| {
                let words = node
                    .label
                    .as_ref()
                    .map_or_else(|| title_name(&node.id, menu), |label| label.text.as_str());
                (menu, words)
            });
        for menu in node.triggers.iter().filter_map(menu) {
            let words = title
                .or(parent_title.filter(|_| node.role == NodeRole::Part))
                .filter(|(key, _)| *key == menu)
                .map_or_else(|| name(menu), |(_, words)| words);
            node.menu_names
                .insert(menu, named(node.label.as_ref(), words));
        }
        if let Some((menu, words)) = title {
            node.menu_names
                .insert(menu, named(node.label.as_ref(), words));
        }
        bind(&mut node.children, title);
    }
}

pub(crate) fn serve(nodes: &mut [ShellNode]) {
    bind(nodes, None);
}
