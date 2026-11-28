use std::collections::{BTreeMap, BTreeSet};

use rekindle_types::dto::skin_action::SkinAction;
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
