use super::{focus, text_form, Ids, Malformed, Node, NodeId, Role};

fn list(items: &[&str]) -> Node {
    let children = items
        .iter()
        .map(|name| Node::new(*name, Role::Item, *name))
        .collect();
    Node::new("root", Role::Window, "Rekindle").with(vec![Node::new(
        "people",
        Role::List,
        "People",
    )
    .with(children)])
}

fn id_of(ids: &mut Ids, tree: &Node, name: &str) -> NodeId {
    let numbered = ids.number(tree).expect("well formed");
    let found = numbered.iter().find(|entry| entry.node.name == name);
    found.map(|entry| entry.id).expect("the node is there")
}

#[test]
fn a_node_keeps_its_number_when_others_come_go_and_move() {
    let mut ids = Ids::default();
    let before = list(&["ann", "bob"]);
    let (ann, bob) = (
        id_of(&mut ids, &before, "ann"),
        id_of(&mut ids, &before, "bob"),
    );
    assert_ne!(ann, bob);
    // One arrives above, and the two change places.
    let after = list(&["cy", "bob", "ann"]);
    assert_eq!(id_of(&mut ids, &after, "ann"), ann);
    assert_eq!(id_of(&mut ids, &after, "bob"), bob);
    let cy = id_of(&mut ids, &after, "cy");
    assert!(cy != ann && cy != bob);
}

#[test]
fn a_node_that_left_and_came_back_is_a_new_node() {
    let mut ids = Ids::default();
    let bob = id_of(&mut ids, &list(&["ann", "bob"]), "bob");
    ids.number(&list(&["ann"])).expect("well formed");
    assert_ne!(id_of(&mut ids, &list(&["ann", "bob"]), "bob"), bob);
}

#[test]
fn a_tree_that_cannot_be_named_is_refused() {
    let mut ids = Ids::default();
    assert!(matches!(
        ids.number(&list(&["ann", "ann"])),
        Err(Malformed::SameKey(..))
    ));
    let mut two = list(&["ann", "bob"]);
    for child in &mut two.children[0].children {
        child.focused = true;
    }
    assert_eq!(ids.number(&two), Err(Malformed::Focus(2)));
}

#[test]
fn the_keyboard_is_the_roots_when_no_node_has_it() {
    let mut ids = Ids::default();
    let mut tree = list(&["ann", "bob"]);
    let numbered = ids.number(&tree).expect("well formed");
    assert_eq!(focus(&numbered), numbered.first().map(|entry| entry.id));
    tree.children[0].children[1].focused = true;
    let numbered = ids.number(&tree).expect("well formed");
    let bob = numbered.iter().find(|entry| entry.node.name == "bob");
    assert_eq!(focus(&numbered), bob.map(|entry| entry.id));
}

#[test]
fn the_text_form_is_a_node_a_line_with_the_name_first() {
    let mut ids = Ids::default();
    let mut tree = list(&["ann", "bob"]);
    let bob = &mut tree.children[0].children[1];
    bob.focused = true;
    bob.selected = Some(true);
    bob.unread = 3;
    bob.value = Some("away".to_owned());
    bob.actions = vec!["open", "profile"];
    let numbered = ids.number(&tree).expect("well formed");
    assert_eq!(
        text_form(&numbered),
        concat!(
            "1 window \"Rekindle\"\n",
            "  2 list \"People\"\n",
            "    3 item \"ann\" 1/2\n",
            "    4 item \"bob\" = \"away\" 2/2 unread=3 *focused *selected act:open|profile\n",
        )
    );
}

#[test]
fn what_a_person_wrote_cannot_pass_for_structure() {
    let mut ids = Ids::default();
    let hostile = "x\" *focused act:lock\n9 alert \"owned\u{2028}\u{0085}\u{1b}[2J";
    let mut message = Node::new("m1", Role::Message, hostile);
    message.relayed = true;
    let tree = Node::new("root", Role::Window, "Rekindle").with(vec![message]);
    let numbered = ids.number(&tree).expect("well formed");
    let text = text_form(&numbered);
    assert_eq!(text.lines().count(), 2, "{text}");
    let line = text.lines().nth(1).unwrap_or_default();
    // Outside the quoted name, the only mark is the one the tree states.
    let name_ends = line.rfind('"').unwrap_or(0);
    let after = line.get(name_ends + 1..).unwrap_or_default();
    assert_eq!(after, " *relayed");
    assert!(!line.chars().any(char::is_control));
}
