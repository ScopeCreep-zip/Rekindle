//! A frame as a tree of named things: what a screen reader reads and what
//! an agent acts on. Drawing records it beside the cells it writes.

#[cfg(unix)]
pub mod bridge;
pub mod door;
mod text_form;

use std::collections::HashMap;

use ratatui::layout::Rect;

pub use text_form::text_form;

/// What a node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Window,
    /// The row of tabs, of sessions, or of minimised panes.
    Strip,
    Tab,
    List,
    Item,
    /// A section's name inside a list.
    Heading,
    Pane,
    Message,
    /// Where text is typed.
    Composer,
    /// Shown over the panes, taking the keys.
    Dialog,
    /// Said without interrupting.
    Status,
    /// Said at once.
    Alert,
}

impl Role {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Strip => "strip",
            Self::Tab => "tab",
            Self::List => "list",
            Self::Item => "item",
            Self::Heading => "heading",
            Self::Pane => "pane",
            Self::Message => "message",
            Self::Composer => "composer",
            Self::Dialog => "dialog",
            Self::Status => "status",
            Self::Alert => "alert",
        }
    }
}

/// One thing on screen.
#[derive(Clone, PartialEq, Eq)]
pub struct Node {
    /// Tells it from its siblings, and is the same in every frame.
    pub key: String,
    pub role: Role,
    pub name: String,
    pub value: Option<String>,
    /// `None` where being selected has no meaning.
    pub selected: Option<bool>,
    pub focused: bool,
    /// Its text was written by someone else.
    pub relayed: bool,
    /// How many things wait unread under it.
    pub unread: u32,
    pub bounds: Rect,
    /// The names of the actions that work on it now.
    pub actions: Vec<&'static str>,
    pub children: Vec<Node>,
}

/// Its key, name and value hold what people wrote and what identifies
/// them: none of the three is printed.
impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node")
            .field("role", &self.role)
            .field("selected", &self.selected)
            .field("focused", &self.focused)
            .field("relayed", &self.relayed)
            .field("unread", &self.unread)
            .field("bounds", &self.bounds)
            .field("actions", &self.actions)
            .field("children", &self.children)
            .finish_non_exhaustive()
    }
}

impl Node {
    pub fn new(key: impl Into<String>, role: Role, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            role,
            name: name.into(),
            value: None,
            selected: None,
            focused: false,
            relayed: false,
            unread: 0,
            bounds: Rect::default(),
            actions: Vec::new(),
            children: Vec::new(),
        }
    }

    #[must_use]
    pub const fn at(mut self, bounds: Rect) -> Self {
        self.bounds = bounds;
        self
    }

    #[must_use]
    pub fn with(mut self, children: Vec<Self>) -> Self {
        self.children = children;
        self
    }
}

/// What a reader of the tree asked for, by the node's number.
#[derive(Debug)]
pub enum Asked {
    /// Do what the node does.
    Activate(NodeId),
    /// Give the node the keyboard.
    Focus(NodeId),
    /// A request through the door, and where its one answer goes.
    Request(
        door::Request,
        tokio::sync::oneshot::Sender<door::DoorAnswer>,
    ),
}

/// The number of a node, the same for the same path of keys in every frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

/// A node with its number, its parent's, and its place among its siblings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbered<'a> {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub depth: usize,
    /// Its place among its siblings, from 1, and how many there are.
    pub of_set: (usize, usize),
    pub node: &'a Node,
}

/// Numbers given to paths of keys, kept between frames.
#[derive(Debug, Default)]
pub struct Ids {
    known: HashMap<Vec<String>, NodeId>,
    next: u64,
}

/// What is wrong with a tree.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Malformed {
    #[error("two children of one node share a key; the nodes are numbered {0:?} and {1:?}")]
    SameKey(NodeId, NodeId),
    #[error("{0} nodes have the keyboard; one may")]
    Focus(usize),
}

impl Ids {
    fn of(&mut self, path: &[String]) -> NodeId {
        if let Some(id) = self.known.get(path) {
            return *id;
        }
        self.next += 1;
        let id = NodeId(self.next);
        self.known.insert(path.to_vec(), id);
        id
    }

    /// Number every node of `root`, parents before children. Paths that
    /// are not in this tree are forgotten.
    pub fn number<'a>(&mut self, root: &'a Node) -> Result<Vec<Numbered<'a>>, Malformed> {
        let mut out = Vec::new();
        let mut path = Vec::new();
        self.walk(root, None, 0, (1, 1), &mut path, &mut out)?;
        let live: std::collections::HashSet<NodeId> = out.iter().map(|node| node.id).collect();
        self.known.retain(|_, id| live.contains(id));
        let focused = out.iter().filter(|node| node.node.focused).count();
        if focused > 1 {
            return Err(Malformed::Focus(focused));
        }
        Ok(out)
    }

    fn walk<'a>(
        &mut self,
        node: &'a Node,
        parent: Option<NodeId>,
        depth: usize,
        of_set: (usize, usize),
        path: &mut Vec<String>,
        out: &mut Vec<Numbered<'a>>,
    ) -> Result<(), Malformed> {
        path.push(node.key.clone());
        let id = self.of(path);
        out.push(Numbered {
            id,
            parent,
            depth,
            of_set,
            node,
        });
        let mut seen: HashMap<&str, NodeId> = HashMap::new();
        let count = node.children.len();
        for (at, child) in node.children.iter().enumerate() {
            path.push(child.key.clone());
            let child_id = self.of(path);
            path.pop();
            if let Some(other) = seen.insert(child.key.as_str(), child_id) {
                return Err(Malformed::SameKey(other, child_id));
            }
            self.walk(child, Some(id), depth + 1, (at + 1, count), path, out)?;
        }
        path.pop();
        Ok(())
    }
}

/// The node that has the keyboard, the root when none says it has.
pub fn focus(numbered: &[Numbered<'_>]) -> Option<NodeId> {
    numbered
        .iter()
        .find(|node| node.node.focused)
        .or(numbered.first())
        .map(|node| node.id)
}

#[cfg(test)]
#[path = "a11y_tests.rs"]
mod tests;
