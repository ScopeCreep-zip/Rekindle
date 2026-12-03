//! Bind view title text and the separate button drawn under it, keeping
//! each node's own geometry, artwork and events.

use rekindle_types::dto::skin_action::{NodeTrigger, SkinAction};
use rekindle_types::dto::skin_tree::{NodeRole, NodeSpan, SkinNode, ViewKey};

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

/// Gives every console label paged by the views' control group `group`
/// its Communities caption at the Communities view's `page` (rule N4,
/// [`super::place`]): Combat's `[ConsoleText]` (`ControlGroupId=1`, the
/// views' group) names the view the knob turns to, one caption per page
/// (`BuddyText`, `ServerText`, `DownloadText`); with no fourth caption it
/// showed nothing when the dial turned to Communities. The caption is the
/// last one's clone, in its place and font, its width the served words'
/// ([`super::content::width`]).
pub(super) fn console_communities(nodes: &mut [SkinNode], group: Option<u16>, page: u16) {
    for node in nodes {
        let paged = node.role == NodeRole::ConsoleLabel
            && group.is_some()
            && node.control_group == group
            && node.children.len() == usize::from(page)
            && !node
                .children
                .iter()
                .any(|c| c.role == NodeRole::ViewTitle(ViewKey::Communities));
        let last = node
            .children
            .iter()
            .rposition(|c| matches!(c.role, NodeRole::ViewTitle(_)));
        if let (true, Some(last)) = (paged, last) {
            let mut caption = node.children[last].clone();
            caption.id.push_str(".Communities");
            caption.role = NodeRole::ViewTitle(ViewKey::Communities);
            caption.shows_with = Some(ViewKey::Communities);
            let words = ViewKey::Communities.title();
            if let Some(label) = caption.label.as_mut() {
                words.clone_into(&mut label.text);
            }
            if let (Some(fit), NodeSpan::Fixed { at, .. }) = (caption.fit, caption.x.clone()) {
                caption.x = NodeSpan::Fixed {
                    at,
                    size: super::content::width(fit, words),
                };
            }
            node.children.push(caption);
        }
        console_communities(&mut node.children, group, page);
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
