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

/// Serve a text-and-button tab assembly as a title with a separately
/// actionable tab. Pack manifests can describe the assembly as an artless
/// tab with the switching button as a part. The authored trigger belongs
/// to the button that owns it, and the Host supplies the title's words.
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
            _ => {}
        }
        bind(&mut node.children);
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
