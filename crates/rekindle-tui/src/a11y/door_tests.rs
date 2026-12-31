use ratatui::layout::Rect;

use super::{Admitted, Published, Refusal, Request, What, MOST_TEXT};
use crate::a11y::{text_form, Ids, Node, NodeId, Role};

/// A window holding a pane with one message and a composer, and one
/// message that is in the tree and not on screen.
fn tree(writing: bool) -> Node {
    let mut message = Node::new("m1", Role::Message, "Ada, 09:12").at(Rect::new(10, 4, 40, 2));
    message.actions = vec!["reply", "copy"];
    message.focused = !writing;
    let mut unseen = Node::new("m2", Role::Message, "Bo, 09:14");
    unseen.actions = vec!["reply"];
    let mut composer =
        Node::new("composer", Role::Composer, "Message").at(Rect::new(10, 20, 40, 1));
    composer.focused = writing;
    composer.actions = vec!["send"];
    let mut pane = Node::new("pane", Role::Pane, "general").at(Rect::new(10, 2, 40, 20));
    pane.actions = vec!["close-pane"];
    let pane = pane.with(vec![message, unseen, composer]);
    Node::new("root", Role::Window, "Rekindle").with(vec![pane])
}

/// The tree published once, and the number of the node keyed `key`.
fn published(root: &Node) -> (Published, impl Fn(&str) -> NodeId + '_) {
    let mut ids = Ids::default();
    let numbered = ids.number(root).expect("well formed");
    let mut published = Published::default();
    published.publish(&text_form(&numbered), &numbered);
    let found: Vec<(String, NodeId)> = numbered
        .iter()
        .map(|entry| (entry.node.key.clone(), entry.id))
        .collect();
    let id = move |key: &str| {
        let entry = found.iter().find(|(held, _)| held == key);
        entry.expect("a node of the tree").1
    };
    (published, id)
}

fn act(revision: u64, node: NodeId, action: &str) -> Request {
    Request {
        revision,
        what: What::Act {
            node,
            action: action.to_owned(),
        },
    }
}

#[test]
fn an_offered_action_retains_the_exact_target_identity() {
    let root = tree(false);
    let (published, id) = published(&root);
    assert_eq!(published.revision(), 1);
    assert_eq!(
        published.check(&act(1, id("m1"), "reply")),
        Ok(Admitted::Act {
            node: id("m1"),
            action: "reply"
        })
    );
    // The pane itself remains the target, not a child at a computed cell.
    assert_eq!(
        published.check(&act(1, id("pane"), "close-pane")),
        Ok(Admitted::Act {
            node: id("pane"),
            action: "close-pane"
        })
    );
}

#[test]
fn each_check_has_a_refusal_that_says_what_would_pass() {
    let root = tree(false);
    let (published, id) = published(&root);
    let check = |request: &Request| published.check(request).expect_err("refused");
    assert_eq!(check(&act(0, id("m1"), "reply")), Refusal::Moved { now: 1 });
    assert_eq!(check(&act(7, id("m1"), "reply")), Refusal::Moved { now: 1 });
    assert_eq!(check(&act(1, NodeId(999), "reply")), Refusal::NoSuchNode);
    assert_eq!(check(&act(1, id("m2"), "reply")), Refusal::OffScreen);
    let not_offered = Refusal::NotOffered {
        offered: vec!["reply", "copy"],
    };
    assert_eq!(check(&act(1, id("m1"), "delete")), not_offered);
    assert_eq!(check(&act(1, id("m1"), "")), not_offered);
    assert!(not_offered.to_string().contains("reply, copy"));
    // An old revision is said before anything about the node.
    assert_eq!(check(&act(0, NodeId(999), "x")), Refusal::Moved { now: 1 });
}

#[test]
fn text_goes_only_where_text_is_being_taken() {
    let text = |revision: u64, text: &str| Request {
        revision,
        what: What::Text(text.to_owned()),
    };
    let reading = tree(false);
    let (published, _) = published(&reading);
    assert_eq!(
        published.check(&text(1, "hello")),
        Err(Refusal::NothingTakesText)
    );
    let writing = tree(true);
    let (published, _) = self::published(&writing);
    assert_eq!(
        published.check(&text(1, "j")),
        Ok(Admitted::Text("j".to_owned()))
    );
    assert_eq!(
        published.check(&text(1, "")),
        Ok(Admitted::Text(String::new()))
    );
    let most = "x".repeat(MOST_TEXT);
    assert!(published.check(&text(1, &most)).is_ok(), "the most text");
    let over = "x".repeat(MOST_TEXT + 1);
    assert_eq!(published.check(&text(1, &over)), Err(Refusal::TooLong));
}

#[test]
fn the_revision_goes_up_only_when_the_tree_is_another() {
    let root = tree(false);
    let mut ids = Ids::default();
    let mut published = Published::default();
    for _ in 0..3 {
        let numbered = ids.number(&root).expect("well formed");
        published.publish(&text_form(&numbered), &numbered);
    }
    assert_eq!(published.revision(), 1, "the same tree three times");
    let other = tree(true);
    let numbered = ids.number(&other).expect("well formed");
    published.publish(&text_form(&numbered), &numbered);
    assert_eq!(published.revision(), 2);
    assert_eq!(published.text(), text_form(&numbered));
}

#[test]
fn a_node_that_is_gone_has_no_place() {
    let root = tree(false);
    let (published, id) = published(&root);
    assert_eq!(published.place(id("m1")), Some((30, 5)));
    assert_eq!(published.place(id("m2")), None, "not on screen");
    assert_eq!(published.place(NodeId(999)), None);
}

#[test]
fn ancestry_disambiguates_identical_child_keys_in_different_panes() {
    let root = Node::new("root", Role::Window, "Rekindle").with(
        ["left", "right"]
            .map(|key| {
                Node::new(key, Role::Pane, "Conversation").with(vec![Node::new(
                    "composer",
                    Role::Composer,
                    "Message",
                )])
            })
            .to_vec(),
    );
    let mut ids = Ids::default();
    let numbered = ids.number(&root).expect("sibling-local keys");
    let mut published = Published::default();
    published.publish(&text_form(&numbered), &numbered);
    for child in numbered
        .iter()
        .filter(|entry| entry.node.role == Role::Composer)
    {
        let path: Vec<_> = published.ancestry(child.id).collect();
        assert_eq!(path.len(), 3);
        assert_eq!(Some(path[1]), child.parent);
        assert_eq!(published.parent(path[2]), None);
    }
    assert_eq!(published.ancestry(NodeId(999)).count(), 0);
    let removed = numbered[2].id;
    let empty = Node::new("root", Role::Window, "Rekindle");
    let numbered = ids.number(&empty).expect("empty window");
    published.publish(&text_form(&numbered), &numbered);
    assert_eq!(published.ancestry(removed).count(), 0);
}
