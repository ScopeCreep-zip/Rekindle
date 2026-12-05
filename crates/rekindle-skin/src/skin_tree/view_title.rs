//! Bind view title text and the separate button drawn under it, keeping
//! each node's own geometry, artwork and events.

use rekindle_types::dto::skin_action::{NodeTrigger, SkinAction};
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, ViewKey};

use crate::import::tree::Node;

/// The view named by a text component's Xfire string resource.
pub(super) fn binding(component: &Node) -> Option<ViewKey> {
    if !component
        .attr_ci("Class")?
        .trim()
        .eq_ignore_ascii_case("Text")
    {
        return None;
    }
    let text = component.children_named("Text").next()?.text.trim();
    match text.to_ascii_lowercase().as_str() {
        "friendstitle" => Some(ViewKey::Friends),
        "servertitle" => Some(ViewKey::Servers),
        "downloadtitle" => Some(ViewKey::Files),
        _ => None,
    }
}

/// A press on a part of a tab assembly that actually selects its view.
fn selects_view(trigger: &NodeTrigger) -> bool {
    trigger.presses()
        && matches!(
            trigger.run,
            SkinAction::GroupPage { .. } | SkinAction::ShowView(_)
        )
}

/// Classify a bound title by its own input, and recognize the authored
/// tab button by the switching event it carries under the title.
pub(super) fn authored(
    component: Option<&Node>,
    has_art: bool,
    parent: Option<NodeRole>,
    triggers: &[NodeTrigger],
) -> Option<NodeRole> {
    if let Some(view) = component.filter(|_| !has_art).and_then(binding) {
        return Some(if triggers.iter().any(NodeTrigger::presses) {
            NodeRole::Tab(view)
        } else {
            NodeRole::ViewTitle(view)
        });
    }
    match parent {
        Some(NodeRole::ViewTitle(view)) if triggers.iter().any(selects_view) => {
            Some(NodeRole::Tab(view))
        }
        _ => None,
    }
}

/// Bind view titles in compiled manifests predating the importer's text
/// binding. Keep the tab press on its authored button and the console
/// captions on their authored pages.
pub(crate) fn bind(nodes: &mut [SkinNode]) {
    for node in nodes {
        match node.role {
            NodeRole::Tab(view) if node.art.is_none() && node.triggers.is_empty() => {
                if let Some(button) = node.children.iter_mut().find(|child| {
                    child.role == NodeRole::Part && child.triggers.iter().any(selects_view)
                }) {
                    node.role = NodeRole::ViewTitle(view);
                    button.role = NodeRole::Tab(view);
                }
            }
            NodeRole::ConsoleLabel => bind_console(&mut node.children),
            _ => {}
        }
        bind(&mut node.children);
    }
}

/// Combat's `combat.ini:431-460` binds these three parts to the same
/// resources as the text tabs. The compiled manifest stores only the IDs.
fn bind_console(parts: &mut [SkinNode]) {
    for part in parts {
        if part.role != NodeRole::Part || part.fit.is_none() || !part.triggers.is_empty() {
            continue;
        }
        let view = match part.id.as_str() {
            "BuddyText" => ViewKey::Friends,
            "ServerText" => ViewKey::Servers,
            "DownloadText" => ViewKey::Files,
            _ => continue,
        };
        part.role = NodeRole::ViewTitle(view);
    }
}

/// The view of a tab, using the outer title's placement for a composite.
pub(super) fn tab_key(node: &SkinNode) -> Option<ViewKey> {
    match node.role {
        NodeRole::Tab(view) => Some(view),
        NodeRole::ViewTitle(view)
            if node.children.iter().any(|c| c.role == NodeRole::Tab(view)) =>
        {
            Some(view)
        }
        _ => None,
    }
}
