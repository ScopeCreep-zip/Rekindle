use super::*;

#[test]
fn authored_direct_chat_toolbar_respects_the_menu_and_history_in_every_pack() {
    let mut symbiosis = false;
    for pack in crate::builtin::PACKS {
        let package = crate::package::read(pack.bytes).unwrap();
        let manifest = crate::manifest::served(&package).unwrap();
        let Some(chat) = manifest.windows.get(&SkinWindow::Chat) else {
            continue;
        };
        let Some(tree) = &chat.tree else { continue };
        let min = crate::shape::authored_minimum(SkinWindow::Chat, chat).unwrap();
        let (min_w, min_h) = (i32::from(min.0), i32::from(min.1));
        let sizes = [(min_w, min_h), (min_w + 64, min_h + 48), LARGE];
        let has_toolbar = tree
            .root
            .iter()
            .any(|node| node.role == NodeRole::Slot(SlotKey::DirectChatToolbar));
        if pack.id == "symbiosis" {
            symbiosis = has_toolbar;
            for (width, height) in [(407, 293), (407, 301)] {
                let boxes = tree.boxes(width, height);
                let (_, [_, _, _, history]) = boxes
                    .iter()
                    .find(|(node, _)| node.role == NodeRole::Slot(SlotKey::ChatArea))
                    .unwrap();
                assert_eq!(*history, height - 201);
                assert!(fits(&boxes, width, height));
            }
        }
        if has_toolbar {
            for (w, h) in sizes {
                let boxes = tree.boxes(w, h);
                let (_, toolbar) = boxes
                    .iter()
                    .find(|(node, _)| node.role == NodeRole::Slot(SlotKey::DirectChatToolbar))
                    .unwrap();
                for (node, area) in &boxes {
                    if matches!(
                        node.role,
                        NodeRole::MenuTitle | NodeRole::Slot(SlotKey::ChatArea)
                    ) {
                        assert!(
                            !overlap(*toolbar, *area),
                            "{} at {w}x{h}: toolbar {toolbar:?} meets {} {area:?}",
                            pack.id,
                            node.id
                        );
                    }
                }
            }
        }
    }
    assert!(
        symbiosis,
        "Symbiosis has a clear menu strip for its status row"
    );
}

#[test]
fn authored_toolbar_styles_keep_the_controls_on_the_served_row() {
    let css = include_str!("../../../../src/styles/skin-tree.css");
    let (_, tail) = css
        .split_once(r#"[data-skin-role="slot:directChatToolbar"] .chat-peer-status {"#)
        .unwrap();
    let (rule, _) = tail.split_once('}').unwrap();
    assert!(rule.contains("block-size: 100%;"));
    assert!(rule.contains("min-block-size: 0;"));
    assert!(rule.contains("flex-wrap: nowrap;"));
}
