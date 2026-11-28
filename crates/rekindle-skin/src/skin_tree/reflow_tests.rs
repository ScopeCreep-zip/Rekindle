use std::collections::{BTreeMap, BTreeSet};

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_action::{AppSignal, Capability, NodeState, SkinAction, SkinEvent};
use rekindle_types::dto::skin_tree::{NodeRole, ShellNode, ViewKey};

use crate::{builtin, serve, validate};

fn index<'a>(nodes: &'a [ShellNode], out: &mut BTreeMap<&'a str, &'a ShellNode>) {
    for node in nodes {
        assert!(out.insert(&node.id, node).is_none());
        index(&node.children, out);
    }
}

#[test]
fn every_served_flow_preserves_the_tree_controls_and_resource_inventory() {
    let mut pack_control = false;
    let mut tabbed_buttons = false;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let address = canonical.address();
        let sheet = serve::stylesheet(&canonical.bytes, &address).unwrap();
        let frames = serve::frames(&canonical.bytes, &address).unwrap();
        for shell in sheet.shells {
            let Some(flow) = shell.reflow else {
                assert!(shell.popup.is_some(), "{}", pack.id);
                continue;
            };
            let frame = frames
                .iter()
                .find(|frame| frame.window == shell.window)
                .unwrap();
            let tree = frame.layout.tree.as_ref().unwrap();
            let mut by_id = BTreeMap::new();
            index(&shell.root, &mut by_id);
            let flow_ids: BTreeSet<_> = flow.nodes.iter().map(|node| node.id.as_str()).collect();
            assert_eq!(flow_ids.len(), flow.nodes.len());
            assert_eq!(flow_ids, by_id.keys().copied().collect());
            assert!(flow
                .nodes
                .windows(2)
                .all(|pair| pair[0].section <= pair[1].section));
            let known = |href: &str| {
                shell
                    .images
                    .iter()
                    .chain(&sheet.images)
                    .chain(sheet.frame_images.get(&shell.window).into_iter().flatten())
                    .any(|image| image == href)
            };
            for (authored, _) in tree.boxes(i32::from(shell.min_width), i32::from(shell.min_height))
            {
                let matching = by_id[authored.id.as_str()];
                assert_eq!(matching.role, authored.role);
                assert_eq!(matching.triggers, authored.triggers);
                assert_eq!(matching.shows_with, authored.shows_with);
                assert_eq!(matching.control_group, authored.control_group);
                let reflow = flow
                    .nodes
                    .iter()
                    .find(|node| node.id == authored.id)
                    .unwrap();
                if authored.interactive() {
                    assert!(reflow.label.is_some(), "{} {}", pack.id, authored.id);
                }
                if authored
                    .presses()
                    .any(|trigger| matches!(trigger.run, SkinAction::LaunchUrl(_)))
                {
                    pack_control = true;
                }
                if authored.role == NodeRole::ButtonRow(ViewKey::Servers) {
                    tabbed_buttons = true;
                }
                if let Some(art) = &reflow.art {
                    for piece in art
                        .normal
                        .values()
                        .chain(art.states.values().flatten().map(|(_, p)| p))
                        .chain(art.refused.iter().flatten().map(|(_, p)| p))
                    {
                        assert!(
                            known(&piece.image),
                            "{} {} {}",
                            pack.id,
                            authored.id,
                            piece.image
                        );
                    }
                }
            }
            for strip in &flow.strips {
                assert!(known(&strip.image), "{}: {}", pack.id, strip.image);
            }
        }
    }
    assert!(pack_control);
    assert!(tabbed_buttons);
}

#[test]
fn view_header_titles_and_their_buttons_are_served_separately() {
    for pack_id in [
        "onyx",
        "simple-x",
        "spacecowboy",
        "xfire-classic",
        "stealthx",
    ] {
        let (_, pack) = builtin::find(&format!("builtin:{pack_id}")).unwrap();
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        let popup = (pack_id == "stealthx").then_some("MainMenuPopup");
        let shell = sheet
            .shells
            .iter()
            .find(|shell| {
                shell.window == SkinWindow::Main
                    && shell.popup.as_ref().map(|popup| popup.name.as_str()) == popup
            })
            .unwrap();
        let mut by_id = BTreeMap::new();
        index(&shell.root, &mut by_id);
        for (stem, view, page) in [
            ("TabNormal", ViewKey::Friends, 0),
            ("TabServer", ViewKey::Servers, 1),
            ("TabDownload", ViewKey::Files, 2),
        ] {
            let title = by_id[format!("{stem}Text").as_str()];
            assert_eq!(title.role, NodeRole::ViewTitle(view), "{pack_id} {stem}");
            assert_eq!(
                title.label.as_ref().unwrap().text,
                view.title(),
                "{pack_id} {stem}"
            );
            assert!(title.triggers.is_empty(), "{pack_id} {stem}");
            assert!(title.disabled_by.is_none(), "{pack_id} {stem}");
            let button = title
                .children
                .iter()
                .find(|node| node.id == format!("{stem}Button"))
                .unwrap();
            assert_eq!(button.role, NodeRole::Tab(view), "{pack_id} {stem}");
            assert!(
                button.triggers.iter().any(|trigger| {
                    trigger.on == SkinEvent::LeftDown
                        && trigger.run == SkinAction::GroupPage { group: 1, page }
                }),
                "{pack_id} {stem}"
            );
        }
    }
}

#[test]
fn symbiosis_retains_the_room_name_field_with_a_host_refusal() {
    let (_, pack) = builtin::find(builtin::DEFAULT).unwrap();
    let canonical = validate::run(pack.bytes).unwrap();
    let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
    let main = sheet
        .shells
        .iter()
        .find(|shell| shell.window == SkinWindow::Main && shell.popup.is_none())
        .unwrap();
    let mut by_id = BTreeMap::new();
    index(&main.root, &mut by_id);
    let room = by_id["ChatRoomEdit"];
    assert_eq!(room.role, NodeRole::RoomName);
    assert_eq!(room.label.as_ref().unwrap().text, "Room name");
    assert!(room.disabled_by.is_some());
    assert!(room.triggers.iter().any(|trigger| {
        trigger.on == SkinEvent::App(AppSignal::Cannot(Capability::EditRoomName))
            && trigger.run == SkinAction::SetState(NodeState::Disabled)
    }));
}
