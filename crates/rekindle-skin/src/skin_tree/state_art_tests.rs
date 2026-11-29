use crate::skin_tree::tests::{fixed, layout, n};
use crate::skin_tree::validate;
use rekindle_types::dto::skin_tree::{NodeArt, NodeRole, SkinTree};

#[test]
fn validation_refuses_co_visible_duplicate_art_and_accepts_pages_and_layers() {
    let mut first = n("First", NodeRole::Decor, fixed(0, 7), fixed(0, 7));
    first.art = Some(NodeArt::middle("first.png".to_owned(), 7, 7));
    let mut second = first.clone();
    second.id = "Second".to_owned();
    second.art = Some(NodeArt::middle("second.png".to_owned(), 7, 7));
    let mut owner = n("Control", NodeRole::Group, fixed(0, 7), fixed(0, 7));
    owner.children = vec![first, second];
    let layout = layout(None);
    let mut tree = SkinTree {
        restored_status_controls: Vec::new(),
        root: vec![owner],
        outsets: layout.outsets,
    };
    let mut images = std::collections::BTreeMap::from([
        ("first.png".to_owned(), vec![1]),
        ("second.png".to_owned(), vec![1]),
    ]);
    let result = validate::check("tree", &tree, &layout, &images);
    assert!(format!("{:?}", result.unwrap_err()).contains("repeats the paint of First"));
    tree.root[0].control_group = Some(7);
    assert!(validate::check("tree", &tree, &layout, &images).is_ok());
    tree.root[0].control_group = None;
    images.insert("second.png".to_owned(), vec![2]);
    assert!(validate::check("tree", &tree, &layout, &images).is_ok());
}
