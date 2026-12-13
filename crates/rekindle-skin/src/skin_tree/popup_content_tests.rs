use rekindle_types::dto::{skin::SkinWindow, skin_tree::NodeRole};

use crate::{builtin, manifest, package, serve};

#[test]
fn popup_info_slot_keeps_room_for_the_profile_action() {
    assert_popup_info_height(SkinWindow::Chat, 96);
}

#[test]
fn popup_community_info_slot_keeps_room_for_the_default_sections() {
    assert_popup_info_height(SkinWindow::Community, 176);
}

fn assert_popup_info_height(window: SkinWindow, usable_height: i32) {
    let mut checked = 0;
    let mut short = Vec::new();
    for (index, pack) in builtin::PACKS.iter().enumerate() {
        let package = package::read(pack.bytes).unwrap();
        let manifest = manifest::served(&package).unwrap();
        let Some(layout) = manifest.windows.get(&window) else {
            continue;
        };
        let sheet = serve::stylesheet(pack.bytes, builtin::address(index)).unwrap();
        for popup in sheet
            .shells
            .iter()
            .filter(|shell| shell.window == window)
            .filter_map(|shell| shell.popup.as_ref())
        {
            let tree = &layout.popups[&popup.name].tree;
            let size = [
                i32::from(popup.width.max(popup.min_width)),
                i32::from(popup.min_height),
            ];
            for (node, [_, top, _, height]) in tree.boxes(size[0], size[1]) {
                if node.role != NodeRole::InfoView {
                    continue;
                }
                checked += 1;
                let visible = (top + height).min(size[1]) - top.max(0);
                let content = visible - i32::from(node.inset.map_or(0, |inset| inset.top)) - 12;
                if content < usable_height {
                    short.push(format!(
                        "{} {} at {size:?}: {content}px",
                        pack.id, popup.name
                    ));
                }
            }
        }
    }
    assert!(checked > 0, "no built-in {window:?} InfoView popups");
    assert!(
        short.is_empty(),
        "{window:?} needs {usable_height}px: {short:?}"
    );
}
