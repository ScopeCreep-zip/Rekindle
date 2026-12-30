//! The tree for the desktop's assistive technology, through AccessKit. A
//! request that comes back is only queued here: the client's own loop
//! decides what it does, as it does for a key.

use std::sync::Arc;

use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, Live, Node as Out,
    NodeId as OutId, Rect, Role as OutRole, TreeId, TreeInfo, TreeUpdate,
};
use parking_lot::Mutex;
use tokio::sync::mpsc;

use super::{focus, Asked, NodeId, Numbered, Role};

const fn role(role: Role) -> OutRole {
    match role {
        Role::Window => OutRole::Window,
        Role::Strip => OutRole::TabList,
        Role::Tab => OutRole::Tab,
        Role::List => OutRole::List,
        Role::Item => OutRole::ListItem,
        Role::Heading => OutRole::Heading,
        Role::Pane => OutRole::Pane,
        Role::Message => OutRole::Article,
        Role::Composer => OutRole::MultilineTextInput,
        Role::Dialog => OutRole::Dialog,
        Role::Status => OutRole::Status,
        Role::Alert => OutRole::Alert,
    }
}

/// The whole tree as one update. Every node is sent: the tree is small, and
/// an update that names a node replaces all of it.
pub fn update(numbered: &[Numbered<'_>]) -> Option<TreeUpdate> {
    let root = numbered.first()?.id;
    let nodes = numbered
        .iter()
        .map(|entry| {
            let node = entry.node;
            let mut out = Out::new(role(node.role));
            out.set_label(node.name.as_str());
            if let Some(value) = &node.value {
                out.set_value(value.as_str());
            }
            if let Some(selected) = node.selected {
                out.set_selected(selected);
            }
            let (place, of) = entry.of_set;
            if of > 1 {
                out.set_position_in_set(place);
                out.set_size_of_set(of);
            }
            match node.role {
                Role::Status => out.set_live(Live::Polite),
                Role::Alert => out.set_live(Live::Assertive),
                Role::Window
                | Role::Strip
                | Role::Tab
                | Role::List
                | Role::Item
                | Role::Heading
                | Role::Pane
                | Role::Message
                | Role::Composer
                | Role::Dialog => {}
            }
            // A node that is not on screen has no place to state.
            let area = node.bounds;
            if area.width > 0 && area.height > 0 {
                out.set_bounds(Rect {
                    x0: f64::from(area.x),
                    y0: f64::from(area.y),
                    x1: f64::from(area.right()),
                    y1: f64::from(area.bottom()),
                });
            }
            if !node.actions.is_empty() {
                out.add_action(accesskit::Action::Click);
            }
            out.add_action(accesskit::Action::Focus);
            let children: Vec<OutId> = numbered
                .iter()
                .filter(|child| child.parent == Some(entry.id))
                .map(|child| OutId(child.id.0))
                .collect();
            out.set_children(children);
            (OutId(entry.id.0), out)
        })
        .collect();
    Some(TreeUpdate {
        nodes,
        tree: Some(TreeInfo::new(OutId(root.0))),
        tree_id: TreeId::ROOT,
        focus: OutId(focus(numbered).unwrap_or(root).0),
    })
}

struct Initial(Arc<Mutex<Option<TreeUpdate>>>);

impl ActivationHandler for Initial {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.lock().clone()
    }
}

struct Requests(mpsc::UnboundedSender<Asked>);

impl ActionHandler for Requests {
    fn do_action(&mut self, request: ActionRequest) {
        let node = NodeId(request.target_node.0);
        let asked = match request.action {
            accesskit::Action::Click => Asked::Activate(node),
            accesskit::Action::Focus => Asked::Focus(node),
            // Nothing else is offered on any node.
            _ => return,
        };
        // The client is gone when this fails, and so is anyone to tell.
        let _ = self.0.send(asked);
    }
}

struct Deactivated;

impl DeactivationHandler for Deactivated {
    fn deactivate_accessibility(&mut self) {}
}

/// The link to the desktop's accessibility bus.
pub struct Bridge {
    adapter: accesskit_unix::Adapter,
    last: Arc<Mutex<Option<TreeUpdate>>>,
}

impl Bridge {
    /// Join the bus. Requests arrive on the receiver. A desktop with no
    /// bus is found out by the adapter, which then never asks for a tree.
    pub fn open() -> (Self, mpsc::UnboundedReceiver<Asked>) {
        let last = Arc::new(Mutex::new(None));
        let (sender, requests) = mpsc::unbounded_channel();
        let mut adapter =
            accesskit_unix::Adapter::new(Initial(Arc::clone(&last)), Requests(sender), Deactivated);
        adapter.update_window_focus_state(true);
        (Self { adapter, last }, requests)
    }

    /// Publish the frame just drawn. The update is built only when someone
    /// is reading.
    pub fn publish(&mut self, numbered: &[Numbered<'_>]) {
        let Some(update) = update(numbered) else {
            return;
        };
        *self.last.lock() = Some(update.clone());
        self.adapter.update_if_active(|| update);
    }

    /// Say whether the terminal's window has the focus.
    pub fn window_focused(&mut self, focused: bool) {
        self.adapter.update_window_focus_state(focused);
    }
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
