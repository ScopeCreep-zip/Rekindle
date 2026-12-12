//! A pack's view triggers settle (defect 130). A `Show(view)` trigger that
//! moves the shown view (`ShowView`, or `GroupPage` onto a page that is a
//! view) fires the next view's own `Show` triggers in the window, as Xfire's
//! engine did on a view being shown. A cycle of them would page the window
//! forever, so a pack whose `Show` triggers lead back to a view they left is
//! refused here, at import; the window's own pass limit
//! (`signalEffects.ts` `runTriggers`) is only a backstop.

use std::collections::{BTreeMap, BTreeSet};

use rekindle_types::dto::skin::{SkinError, SkinRule};
use rekindle_types::dto::skin_action::{EngineView, SkinAction, SkinEvent};
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode};
use rekindle_types::dto::skin_tree_role::ViewKey;

/// The tree's view for an engine view, as the window maps it
/// (`signalEffects.ts` `viewOf`).
fn view_of(v: &EngineView) -> Option<ViewKey> {
    Some(match v {
        EngineView::Friends => ViewKey::Friends,
        EngineView::Communities => ViewKey::Communities,
        EngineView::ChatRooms => ViewKey::ChatRooms,
        EngineView::Servers => ViewKey::Servers,
        EngineView::Files => ViewKey::Files,
        EngineView::Videos => ViewKey::Videos,
        EngineView::Notifications => ViewKey::Notifications,
        EngineView::Screenshots => ViewKey::Pictures,
        _ => return None,
    })
}

/// The view child `page` of a node of control group `group` shows.
fn page_view(list: &[SkinNode], group: u16, page: u16) -> Option<ViewKey> {
    list.iter().find_map(|n| {
        let own = (n.control_group == Some(group))
            .then(|| n.children.get(usize::from(page)))
            .flatten()
            .and_then(|c| match c.role {
                NodeRole::View(v) => Some(v),
                _ => None,
            });
        own.or_else(|| page_view(&n.children, group, page))
    })
}

/// Every `Show(from)` trigger that shows `to`, as edges `from -> to`.
fn edges(root: &[SkinNode], list: &[SkinNode], out: &mut BTreeMap<ViewKey, BTreeSet<ViewKey>>) {
    for n in list {
        for t in &n.triggers {
            let SkinEvent::Show(on) = &t.on else { continue };
            let Some(from) = view_of(on) else { continue };
            let to = match &t.run {
                SkinAction::ShowView(v) => view_of(v),
                SkinAction::GroupPage { group, page } => page_view(root, *group, *page),
                _ => None,
            };
            if let Some(to) = to.filter(|&to| to != from) {
                out.entry(from).or_default().insert(to);
            }
        }
        edges(root, &n.children, out);
    }
}

/// Whether a walk from `at` along `graph` comes back to a view on `path`.
fn loops(
    graph: &BTreeMap<ViewKey, BTreeSet<ViewKey>>,
    at: ViewKey,
    path: &mut Vec<ViewKey>,
    done: &mut BTreeSet<ViewKey>,
) -> bool {
    if path.contains(&at) {
        return true;
    }
    if !done.insert(at) {
        return false;
    }
    path.push(at);
    let found = graph
        .get(&at)
        .is_some_and(|next| next.iter().any(|&v| loops(graph, v, path, done)));
    path.pop();
    found
}

/// Refuses a tree whose `Show` triggers page between views in a cycle.
///
/// # Errors
/// [`SkinRule::BadValue`] naming `field`.
pub(crate) fn check(field: &str, root: &[SkinNode]) -> Result<(), SkinError> {
    let mut graph = BTreeMap::new();
    edges(root, root, &mut graph);
    let mut done = BTreeSet::new();
    for &start in graph.keys() {
        if loops(&graph, start, &mut Vec::new(), &mut done) {
            return Err(SkinError::new(
                field,
                SkinRule::BadValue {
                    field: field.to_owned(),
                    expected:
                        "view triggers that settle: no Show trigger pages back to a view it left"
                            .to_owned(),
                },
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "view_settle_tests.rs"]
mod tests;
