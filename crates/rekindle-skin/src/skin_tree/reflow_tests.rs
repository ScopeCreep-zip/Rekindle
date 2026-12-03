use std::collections::{BTreeMap, BTreeSet};

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_action::{
    AppSignal, Capability, EngineView, NodeState, NodeTrigger, SkinAction, SkinEvent,
};
use rekindle_types::dto::skin_reflow::{ReflowNode, ReflowShow};
use rekindle_types::dto::skin_tree::{NodeRole, ShellNode, SkinNode, ViewKey};

use crate::{builtin, serve, validate};

fn index<'a>(nodes: &'a [ShellNode], out: &mut BTreeMap<&'a str, &'a ShellNode>) {
    for node in nodes {
        assert!(out.insert(&node.id, node).is_none());
        index(&node.children, out);
    }
}

fn assert_served_control(
    authored: &SkinNode,
    served: &ShellNode,
    notification_page: bool,
    pack: &str,
) {
    let id = &authored.id;
    let (role, shows_with) = if notification_page {
        (NodeRole::Decor, None)
    } else {
        (authored.role, authored.shows_with)
    };
    assert_eq!(served.role, role, "{pack} {id}");
    assert_eq!(served.shows_with, shows_with, "{pack} {id}");
    assert_eq!(served.control_group, authored.control_group, "{pack} {id}");
    assert_eq!(
        served.triggers.len(),
        authored.triggers.len(),
        "{pack} {id}"
    );
    for (trigger, original) in served.triggers.iter().zip(&authored.triggers) {
        assert_eq!(trigger.on, original.on, "{pack} {id}");
        let action = match &original.run {
            SkinAction::ShowView(EngineView::Notifications) if original.on.pointer() => {
                &SkinAction::OpenNotifications
            }
            action => action,
        };
        assert_eq!(&trigger.run, action, "{pack} {id}");
    }
}

fn assert_flow_presentation(
    pack: &str,
    authored: &SkinNode,
    reflow: &ReflowNode,
    parent: Option<&ReflowNode>,
    known: impl Fn(&str) -> bool,
) {
    let id = &authored.id;
    let worded = |label: &Option<String>| label.as_ref().is_some_and(|l| !l.trim().is_empty());
    // A part's presses are its parent's (`SkinNode::presses`): Classic's
    // `FileMenu` is the press region of its `XfireMenuText` title. Omitted
    // from flow only where that parent is drawn as the control.
    let region = authored.role == NodeRole::Part
        && authored.triggers.iter().any(NodeTrigger::presses)
        && parent.is_some_and(|p| matches!(p.show, ReflowShow::Text | ReflowShow::Icon));
    if region {
        assert_eq!(
            reflow.show,
            ReflowShow::None,
            "{pack} {id}: drawn beside its parent"
        );
    } else if authored.interactive() || authored.triggers.iter().any(NodeTrigger::presses) {
        assert!(
            matches!(
                reflow.show,
                ReflowShow::Text | ReflowShow::Icon | ReflowShow::Mount
            ),
            "{pack} {id}"
        );
    }
    // Every interactive control the flow draws itself carries the Host's
    // words: a Text control shows them, an Icon is named by them; only a
    // Mount (the shell's own slot or engine view) names itself.
    if authored.interactive() && reflow.show != ReflowShow::Mount {
        assert!(worded(&reflow.label), "{pack} {id}: no Host label");
    }
    match reflow.show {
        ReflowShow::Text => assert!(worded(&reflow.label), "{pack} {id}"),
        ReflowShow::Icon => {
            if let Some(art) = &reflow.art {
                // The art fits: each drawn piece is the authored node's own
                // single, whole piece at its source size, in every state the
                // node authors, its refusal kept exactly when authored.
                let source = authored
                    .paint_art()
                    .expect("an Icon's art is the node's own");
                let whole = |set: &rekindle_types::dto::skin_tree::NodePieces| {
                    assert_eq!(set.len(), 1, "{pack} {id}: a sliced Icon");
                    let p = set.values().next().unwrap();
                    (p.width, p.height)
                };
                let size = |p: &rekindle_types::dto::skin_tree::NodePiece| (p.width, p.height);
                assert_eq!(size(&art.normal), whole(&source.normal), "{pack} {id}");
                assert_eq!(
                    art.states
                        .iter()
                        .map(|(s, p)| (*s, size(p)))
                        .collect::<Vec<_>>(),
                    source
                        .states
                        .iter()
                        .map(|(s, set)| (*s, whole(set)))
                        .collect::<Vec<_>>(),
                    "{pack} {id}: states"
                );
                assert_eq!(
                    art.refused.as_ref().map(size),
                    source.refused.as_ref().map(whole),
                    "{pack} {id}: refusal"
                );
                for piece in std::iter::once(&art.normal)
                    .chain(art.states.values())
                    .chain(&art.refused)
                {
                    assert!(known(&piece.image), "{pack} {id} {}", piece.image);
                    assert!((1..=48).contains(&piece.width) && (1..=48).contains(&piece.height));
                }
            } else {
                assert!(authored
                    .label
                    .as_ref()
                    .is_some_and(|label| label.glyph.is_some()));
            }
        }
        _ => assert!(reflow.label.is_none(), "{pack} {id}"),
    }
    if reflow.show != ReflowShow::Icon {
        assert!(reflow.art.is_none(), "{pack} {id}");
    }
}

#[test]
fn every_served_flow_preserves_the_tree_controls_and_resource_inventory() {
    let mut pack_control = false;
    let mut tabbed_buttons = false;
    let mut restored_status_arrow = false;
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
            let boxes = tree.boxes(i32::from(shell.min_width), i32::from(shell.min_height));
            let mut parents = BTreeMap::new();
            fn parents_of<'a>(ns: &'a [SkinNode], out: &mut BTreeMap<&'a str, &'a str>) {
                for n in ns {
                    for c in &n.children {
                        out.insert(c.id.as_str(), n.id.as_str());
                    }
                    parents_of(&n.children, out);
                }
            }
            parents_of(&tree.root, &mut parents);
            // Notification gear art follows the unread page in every view.
            let notification_pages: BTreeSet<_> = boxes
                .iter()
                .filter(|(node, _)| {
                    node.triggers.iter().any(|trigger| {
                        let SkinAction::GroupPage { group, .. } = trigger.run else {
                            return false;
                        };
                        trigger.on == SkinEvent::App(AppSignal::NewNotification)
                            && node.control_group == Some(group)
                    })
                })
                .flat_map(|(node, _)| &node.children)
                .filter(|page| page.role == NodeRole::ButtonRow(ViewKey::Notifications))
                .map(|page| page.id.as_str())
                .collect();

            for (authored, _) in &boxes {
                let matching = by_id[authored.id.as_str()];
                assert_served_control(
                    authored,
                    matching,
                    notification_pages.contains(authored.id.as_str()),
                    pack.id,
                );
                let reflow = flow
                    .nodes
                    .iter()
                    .find(|node| node.id == authored.id)
                    .unwrap();
                if authored
                    .presses()
                    .any(|trigger| matches!(trigger.run, SkinAction::LaunchUrl(_)))
                {
                    pack_control = true;
                }
                if authored.role == NodeRole::ButtonRow(ViewKey::Servers) {
                    tabbed_buttons = true;
                }
                let parent = parents
                    .get(authored.id.as_str())
                    .map(|p| flow.nodes.iter().find(|node| node.id == *p).unwrap());
                assert_flow_presentation(pack.id, authored, reflow, parent, known);
                restored_status_arrow |= pack.id == "total-chaos"
                    && shell.window == SkinWindow::Main
                    && authored.role == NodeRole::StatusList
                    && reflow.id == "DownArrow";
            }
        }
    }
    assert!(pack_control);
    assert!(tabbed_buttons);
    assert!(restored_status_arrow);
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

#[test]
fn every_pack_menu_gets_its_accessible_name_from_the_host() {
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        let mut count = 0;
        for shell in sheet.shells {
            let mut by_id = BTreeMap::new();
            index(&shell.root, &mut by_id);
            for node in by_id.into_values() {
                for trigger in &node.triggers {
                    let (SkinAction::Menu(menu) | SkinAction::ContextMenu(menu)) = trigger.run
                    else {
                        continue;
                    };
                    let name = node.menu_names.get(&menu);
                    assert!(
                        name.is_some_and(|name| !name.trim().is_empty()),
                        "{} {} {menu:?}",
                        pack.id,
                        node.id
                    );
                    // WCAG 2.5.3 label in name: a trigger showing words is
                    // named with them (Onyx's Logo shows "Rekindle").
                    if let (Some(name), Some(label)) = (name, &node.label) {
                        assert!(
                            name.to_lowercase().contains(&label.text.to_lowercase()),
                            "{} {} {menu:?}: named {name:?}, shows {:?}",
                            pack.id,
                            node.id,
                            label.text
                        );
                    }
                    count += 1;
                }
            }
        }
        assert!(count > 0, "{}", pack.id);
    }
}

#[test]
fn combat_serves_menu_words_and_paged_console_captions() {
    use rekindle_types::dto::skin_action::EngineMenu;

    let (_, pack) = builtin::find("builtin:combat").unwrap();
    let canonical = validate::run(pack.bytes).unwrap();
    let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
    let main = sheet
        .shells
        .iter()
        .find(|s| s.window == SkinWindow::Main && s.popup.is_none())
        .unwrap();
    let mut by_id = BTreeMap::new();
    index(&main.root, &mut by_id);
    for (id, menu, words) in [
        ("FileMenu", EngineMenu::File, "Rekindle"),
        ("ToolsMenu", EngineMenu::Tool, "Tools"),
        ("HelpMenu", EngineMenu::Help, "Help"),
    ] {
        let title = by_id[format!("{id}Text").as_str()];
        assert_eq!(title.role, NodeRole::MenuTitle);
        let label = title.label.as_ref().unwrap();
        assert_eq!(label.text, words);
        assert_eq!(label.cover, None);
        assert!(title.triggers.is_empty());
        let part = title.children.iter().find(|part| part.id == id).unwrap();
        assert_eq!(part.role, NodeRole::Part);
        assert!(part
            .triggers
            .iter()
            .any(|trigger| trigger.on == SkinEvent::LeftDown
                && trigger.run == SkinAction::Menu(menu)));
        assert_eq!(title.menu_names[&menu], words);
        assert_eq!(part.menu_names[&menu], words);
        if menu == EngineMenu::File {
            let wire = serde_json::to_value(part).unwrap();
            assert_eq!(wire["menuNames"]["file"], "Rekindle");
        }
    }

    let console = by_id["ConsoleText"];
    assert_eq!(console.role, NodeRole::ConsoleLabel);
    assert_eq!(console.control_group, Some(1));
    let flow = &main.reflow.as_ref().unwrap().nodes;
    for (page, (id, view, words)) in [
        ("BuddyText", ViewKey::Friends, "Friends"),
        ("ServerText", ViewKey::Servers, "Servers"),
        ("DownloadText", ViewKey::Files, "Downloads"),
    ]
    .into_iter()
    .enumerate()
    {
        let caption = &console.children[page];
        assert_eq!(caption.id, id);
        assert_eq!(caption.role, NodeRole::ViewTitle(view));
        assert!(caption.triggers.is_empty());
        assert_eq!(caption.label.as_ref().unwrap().text, words);
        assert_eq!(
            flow.iter()
                .find(|entry| entry.id == id)
                .unwrap()
                .label
                .as_deref(),
            Some(words)
        );
    }
}

#[test]
fn symbiosis_uses_the_chat_artwork_name_for_its_actions_menu() {
    use rekindle_types::dto::skin_action::EngineMenu;

    let (_, pack) = builtin::find(builtin::DEFAULT).unwrap();
    let canonical = validate::run(pack.bytes).unwrap();
    let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
    for shell in sheet
        .shells
        .iter()
        .filter(|shell| shell.window != SkinWindow::Main && shell.popup.is_none())
    {
        let mut by_id = BTreeMap::new();
        index(&shell.root, &mut by_id);
        let node = by_id["ActionsMenu"];
        assert_eq!(node.role, NodeRole::MenuTitle);
        assert!(node.label.is_none());
        assert_eq!(node.menu_names[&EngineMenu::Tool], "Actions");
    }
}

#[test]
fn xslimfire_serves_both_authored_menu_text_layers() {
    let (_, pack) = builtin::find("builtin:xslimfire").unwrap();
    let canonical = validate::run(pack.bytes).unwrap();
    let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
    for shell in sheet.shells.iter().filter(|shell| shell.popup.is_none()) {
        let mut by_id = BTreeMap::new();
        index(&shell.root, &mut by_id);
        let titles = match shell.window {
            SkinWindow::Main => [
                ("XfireMenu", "Rekindle"),
                ("ToolsMenu", "Tools"),
                ("HelpMenu", "Help"),
            ],
            _ => [
                ("SystemMenu", "System"),
                ("ActionsMenu", "Actions"),
                ("HelpMenu", "Help"),
            ],
        };
        for (stem, words) in titles {
            let title = by_id[format!("{stem}Text").as_str()];
            assert_eq!(title.role, NodeRole::MenuTitle);
            assert_eq!(title.label.as_ref().unwrap().text, words);
            let layer = title
                .children
                .iter()
                .find(|n| n.id == format!("{stem}TextT"))
                .unwrap();
            assert_eq!(layer.role, NodeRole::Part);
            assert!(layer.triggers.is_empty());
            assert_eq!(layer.label.as_ref().unwrap().text, words);
        }
    }
}

#[test]
fn stealthx_serves_its_popup_send_button_disabled_with_its_caption() {
    let (_, pack) = builtin::find("builtin:stealthx").unwrap();
    let canonical = validate::run(pack.bytes).unwrap();
    let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
    for window in [SkinWindow::Chat, SkinWindow::Community] {
        let popup = sheet
            .shells
            .iter()
            .find(|shell| {
                shell.window == window
                    && shell
                        .popup
                        .as_ref()
                        .is_some_and(|p| p.name == "ChatMenuPopup")
            })
            .unwrap();
        let mut by_id = BTreeMap::new();
        index(&popup.root, &mut by_id);
        let button = by_id["SendButton"];
        assert_eq!(button.role, NodeRole::Button);
        assert_eq!(
            button.disabled_reason.as_deref(),
            Some("Send messages from the conversation window.")
        );
        assert!(button.disabled_by.is_some());
        assert!(button.triggers.iter().all(|trigger| !trigger.on.pointer()));
        let text = button
            .children
            .iter()
            .find(|n| n.id == "SendButtonText")
            .unwrap();
        assert_eq!(text.role, NodeRole::Part);
        assert_eq!(text.label.as_ref().unwrap().text, "Send Text");
        assert!(!text.triggers.iter().any(NodeTrigger::presses));
    }
}

/// Linux skc37: every menu title was drawn twice in flow (Classic's
/// `XfireMenuText` and its press region `FileMenu`; xSLIMFIRE's
/// `<Menu>Text` and its shadow `<Menu>TextT`), and the buddy lists' window
/// buttons were drawn as words. In each served flow's title strip no words
/// are drawn twice, and every window caption control is a compact icon
/// whose art the Host serves.
#[test]
fn every_title_strip_draws_each_words_once_and_its_window_controls_as_icons() {
    use rekindle_types::dto::skin_action::SkinAction as A;
    use rekindle_types::dto::skin_reflow::ReflowSection;
    let mut controls = 0;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let p = crate::package::read(&canonical.bytes).unwrap();
        let m = crate::manifest::served(&p).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let Some(flow) = &shell.reflow else { continue };
            let tree = m.windows[&shell.window].tree.as_ref().unwrap();
            let mut nodes = BTreeMap::new();
            fn all<'a>(ns: &'a [SkinNode], out: &mut BTreeMap<&'a str, &'a SkinNode>) {
                for n in ns {
                    out.insert(n.id.as_str(), n);
                    all(&n.children, out);
                }
            }
            all(&tree.root, &mut nodes);
            // Words drawn by a node, with the action it runs on a press.
            let mut seen: BTreeMap<String, (&str, Option<&A>)> = BTreeMap::new();
            for r in flow
                .nodes
                .iter()
                .filter(|r| r.section == ReflowSection::Title)
            {
                let at = format!("{} {:?} {}", pack.id, shell.window, r.id);
                let n = nodes[r.id.as_str()];
                if r.show == ReflowShow::Text {
                    let words = r.label.clone().unwrap().to_lowercase();
                    let run = n.presses().next().map(|t| &t.run);
                    // Two controls the pack lays for one action keep their
                    // words (Classic's `TheChatXCover` over its logo and its
                    // System menu title both open the System menu).
                    if let Some((first, first_run)) = seen.insert(words.clone(), (&r.id, run)) {
                        assert!(
                            run.is_some() && run == first_run,
                            "{at}: \"{words}\" is drawn again (first by {first})"
                        );
                    }
                }
                let caption = n.role == NodeRole::Button
                    && n.presses()
                        .next()
                        .is_some_and(|t| matches!(t.run, A::Minimize | A::Maximize | A::Close));
                // XGlow's chat close draws its caption across sliced
                // pieces: no complete compact icon, so its words.
                if caption && n.paint_art().is_some_and(|a| a.normal.len() == 1) {
                    controls += 1;
                    assert_eq!(
                        r.show,
                        ReflowShow::Icon,
                        "{at}: a window control drawn as words"
                    );
                    assert!(r.art.is_some(), "{at}: no icon art");
                }
            }
        }
    }
    assert!(controls > 20, "only {controls} window controls checked");
}
