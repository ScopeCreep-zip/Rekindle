//! The built-in source inventory and its installed chat trees.

use crate::{builtin, manifest, package, shape};
use rekindle_types::dto::skin::{RegionState, SkinWindow};
use rekindle_types::dto::skin_tree::{NodeRole, PieceSlot, SlotKey};

#[test]
fn every_builtin_with_a_chat_layout_serves_a_chat_tree() {
    // Each recorded source under legacy/skins declares a ChatSkin layout.
    for pack in builtin::PACKS {
        let package = package::read(pack.bytes).unwrap();
        let manifest = manifest::served(&package).unwrap();
        let tree = manifest
            .windows
            .get(&SkinWindow::Chat)
            .and_then(|layout| layout.tree.as_ref())
            .unwrap_or_else(|| panic!("{} ships a chat layout but has no chat tree", pack.id));
        if pack.id == "total-chaos" {
            let layout = &manifest.windows[&SkinWindow::Chat];
            assert!(
                shape::authored_extent(SkinWindow::Chat, layout, 543, 550),
                "{}: chat should lay authored at 543x550",
                pack.id,
            );
            let boxes = tree.boxes(543, 550);
            let (title, title_box) = boxes
                .iter()
                .find(|(n, _)| n.role == NodeRole::ChatTitle)
                .unwrap();
            assert_eq!(title.id, "UserNameText");
            assert!(title_box[2] > 0, "the authored chat title has no room");
            let file = boxes.iter().find(|(n, _)| n.id == "FileMenu").unwrap().0;
            let label = file
                .label
                .as_ref()
                .expect("rename the baked File menu title");
            assert_eq!(label.text, "Rekindle");
            assert!(label.cover.is_some());
            let (send, _) = boxes
                .iter()
                .find(|(n, _)| n.role == NodeRole::Slot(SlotKey::ChatSend))
                .unwrap();
            let art = send.paint_art().expect("Send uses its authored artwork");
            let normal = &art.normal[&PieceSlot::Middle];
            assert_eq!((normal.width, normal.height), (72, 16));
            for state in [RegionState::Hover, RegionState::Down, RegionState::Disabled] {
                assert!(art.states.contains_key(&state), "Send lacks {state:?} art");
            }
        }
    }
}
