use accesskit::{Live, NodeId as OutId, Role as OutRole};
use ratatui::layout::Rect;

use super::super::{Ids, Node, Role};
use super::update;

fn tree() -> Node {
    let mut ann = Node::new("ann", Role::Item, "ann").at(Rect::new(0, 2, 20, 1));
    ann.selected = Some(true);
    ann.focused = true;
    ann.actions = vec!["open"];
    // Not on screen: it is in the tree and has no place.
    let bob = Node::new("bob", Role::Item, "bob");
    let people = Node::new("people", Role::List, "People").with(vec![ann, bob]);
    let status = Node::new("status", Role::Status, "NORMAL mode, online 4/5");
    Node::new("root", Role::Window, "Rekindle").with(vec![people, status])
}

#[test]
fn the_update_is_the_whole_tree_with_the_keyboard_named() {
    let mut ids = Ids::default();
    let root = tree();
    let numbered = ids.number(&root).expect("well formed");
    let update = update(&numbered).expect("a tree has a root");
    assert_eq!(update.nodes.len(), 5);
    assert_eq!(update.tree.map(|tree| tree.root), Some(OutId(1)));
    let find = |id: u64| update.nodes.iter().find(|(node, _)| *node == OutId(id));
    let (_, window) = find(1).expect("the root");
    assert_eq!(window.role(), OutRole::Window);
    assert_eq!(window.children(), [OutId(2), OutId(5)]);
    let (_, ann) = find(3).expect("ann");
    assert_eq!(ann.label(), Some("ann"));
    assert_eq!(ann.is_selected(), Some(true));
    assert_eq!(
        (ann.position_in_set(), ann.size_of_set()),
        (Some(1), Some(2))
    );
    assert!(ann.bounds().is_some());
    assert_eq!(update.focus, OutId(3));
    let (_, bob) = find(4).expect("bob");
    assert_eq!(bob.is_selected(), None, "not stated is not the same as no");
    assert!(bob.bounds().is_none());
    let (_, status) = find(5).expect("the status");
    assert_eq!(status.live(), Some(Live::Polite));
}

#[test]
fn the_root_has_the_keyboard_when_nothing_does() {
    let mut ids = Ids::default();
    let mut root = tree();
    root.children[0].children[0].focused = false;
    let numbered = ids.number(&root).expect("well formed");
    assert_eq!(update(&numbered).map(|update| update.focus), Some(OutId(1)));
    assert!(update(&[]).is_none());
}
