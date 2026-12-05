//! The order and words of a reflowed window's title strip and composer
//! (Linux skc37): each words drawn once, window controls as icons, and
//! Send after the message field.

use std::collections::BTreeMap;

use rekindle_types::dto::skin_reflow::ReflowShow;
use rekindle_types::dto::skin_tree::{NodeRole, ShellNode, SkinNode};

use super::tests::index;
use crate::{builtin, serve, validate};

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
                .filter(|r| matches!(r.section, ReflowSection::Title | ReflowSection::Controls))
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
                let caption = matches!(n.role, NodeRole::WindowButton(_))
                    || (n.role == NodeRole::Button
                        && n.presses().next().is_some_and(|t| {
                            matches!(t.run, A::Minimize | A::Maximize | A::Close)
                        }));
                // Every window control is an icon: its pack art where that
                // is one compact piece, else the Host's sign (XGlow's chat
                // close, a 93 x 17 banner, Linux skc40), never its words.
                if caption && r.show != ReflowShow::None {
                    controls += 1;
                    assert_eq!(
                        r.show,
                        ReflowShow::Icon,
                        "{at}: a window control drawn as words"
                    );
                    assert!(
                        r.art.is_some() || r.glyph.is_some(),
                        "{at}: an icon with neither art nor a sign"
                    );
                }
            }
        }
    }
    assert!(controls > 20, "only {controls} window controls checked");
}

/// Linux skc37: Classic's and xSLIMFIRE's Send stood on a row of its own
/// above the composer, as their trees lay `ChatSend` before `ChatEdit`. In
/// every served chat-like flow Send comes after the message field, and the
/// typing notice before it.
#[test]
fn every_composer_serves_send_after_the_message_field() {
    use rekindle_types::dto::skin_tree::SlotKey;
    let mut checked = 0;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let Some(flow) = &shell.reflow else { continue };
            let mut by_id = BTreeMap::new();
            index(&shell.root, &mut by_id);
            let at = |key: SlotKey| {
                flow.nodes
                    .iter()
                    .position(|r| by_id[r.id.as_str()].role == NodeRole::Slot(key))
            };
            let (Some(edit), Some(send)) = (at(SlotKey::ChatEdit), at(SlotKey::ChatSend)) else {
                continue;
            };
            checked += 1;
            assert!(
                edit < send,
                "{} {:?}: Send before the message field",
                pack.id,
                shell.window
            );
            if let Some(typing) = at(SlotKey::TypingNotice) {
                assert!(
                    typing < edit,
                    "{} {:?}: the typing notice after the field",
                    pack.id,
                    shell.window
                );
            }
        }
    }
    assert!(checked > 5, "only {checked} composers checked");
}

/// Linux skc37: the compact layout drew "Open panel" on every control that
/// opens a popup, a generic phrase that says nothing of what it opens. Each
/// is named for its popup: "Info view" for one holding the Infoview, "Menu"
/// for a rail of the pack's controls; no served control says "Open panel".
#[test]
fn every_popup_launcher_is_named_for_what_it_opens() {
    use rekindle_types::dto::skin_action::SkinAction;
    let mut wrong = Vec::new();
    let mut launchers = 0;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let Some(flow) = &shell.reflow else { continue };
            let mut by_id = BTreeMap::new();
            index(&shell.root, &mut by_id);
            for r in flow.nodes.iter().filter(|r| r.show != ReflowShow::None) {
                let n = by_id[r.id.as_str()];
                let launches = n
                    .triggers
                    .iter()
                    .any(|t| matches!(t.run, SkinAction::LaunchPopup(_)));
                let label = r.label.as_deref();
                if launches && n.label.is_none() {
                    launchers += 1;
                    if !matches!(label, Some("Info view" | "Menu")) {
                        wrong.push(format!(
                            "{} {:?} {}: {label:?}",
                            pack.id, shell.window, r.id
                        ));
                    }
                } else if label == Some("Open panel") {
                    wrong.push(format!(
                        "{} {:?} {}: \"Open panel\"",
                        pack.id, shell.window, r.id
                    ));
                }
            }
        }
    }
    assert!(launchers > 15, "only {launchers} popup launchers checked");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Linux skc37: Total Chaos's "Open skin website" (`TCLink`) stood on a row
/// of its own above the buddy list's footer buttons. In every served flow a
/// pack's site link comes after every other action, its button bar included.
#[test]
fn every_site_link_follows_the_footer_controls() {
    use rekindle_types::dto::skin_action::SkinAction;
    use rekindle_types::dto::skin_reflow::ReflowSection;
    let mut total_chaos_site_link = false;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let Some(flow) = &shell.reflow else { continue };
            let mut by_id = BTreeMap::new();
            index(&shell.root, &mut by_id);
            let link = |id: &str| {
                by_id[id]
                    .triggers
                    .iter()
                    .any(|t| matches!(t.run, SkinAction::LaunchUrl(_)))
            };
            let actions: Vec<_> = flow
                .nodes
                .iter()
                .filter(|r| r.section == ReflowSection::Actions && r.show != ReflowShow::None)
                .collect();
            let Some(first) = actions.iter().position(|r| link(&r.id)) else {
                continue;
            };
            if pack.id == "total-chaos" && shell.window == SkinWindow::Main {
                assert_eq!(actions[first].id, "TCLink");
                total_chaos_site_link = true;
            }
            assert!(
                actions[first..].iter().all(|r| link(&r.id)),
                "{} {:?}: an action after the site link {}",
                pack.id,
                shell.window,
                actions[first].id
            );
        }
    }
    assert!(
        total_chaos_site_link,
        "Total Chaos lost its buddy-list site link"
    );
}

/// Linux skc37/skc40: Classic's reflowed windows drew a boxed "System"
/// inside the flame, its `TheXCover` (the System menu's press region over
/// the mark) as a Text control. A pressing node inside a node drawn as the
/// Rekindle mark is a Cover over that mark, with the Host's words, and no
/// node inside a mark draws a box of its own.
#[test]
fn a_press_region_inside_the_rekindle_mark_covers_it() {
    let mut covers = Vec::new();
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let Some(flow) = &shell.reflow else { continue };
            let served: BTreeMap<&str, _> = flow.nodes.iter().map(|r| (r.id.as_str(), r)).collect();
            let mut stack: Vec<(&ShellNode, bool)> =
                shell.root.iter().map(|n| (n, false)).collect();
            while let Some((n, under)) = stack.pop() {
                let r = served[n.id.as_str()];
                if under {
                    assert!(
                        matches!(
                            r.show,
                            ReflowShow::Cover | ReflowShow::Group | ReflowShow::None
                        ),
                        "{} {:?} {}: {:?} inside the Rekindle mark",
                        pack.id,
                        shell.window,
                        n.id,
                        r.show
                    );
                    if r.show == ReflowShow::Cover {
                        assert!(
                            r.label.is_some(),
                            "{} {}: a cover without words",
                            pack.id,
                            n.id
                        );
                        covers.push(format!("{} {:?} {}", pack.id, shell.window, n.id));
                    }
                }
                let mark = r.show == ReflowShow::Icon
                    && n.label.as_ref().is_some_and(|l| l.glyph.is_some());
                stack.extend(n.children.iter().map(|c| (c, under || mark)));
            }
        }
    }
    for want in [
        "xfire-classic Main TheXCover",
        "xfire-classic Chat TheChatXCover",
    ] {
        assert!(
            covers.iter().any(|c| c == want),
            "{want} is no cover: {covers:?}"
        );
    }
}

/// Linux skc40: xSLIMFIRE's reflowed chat drew its close and minimize as
/// two red dashes, its art for both a 9 x 5 bar. Every window control drawn
/// with its pack's art draws it at 8 px a side or more; xSLIMFIRE's carry
/// the Host's close and minimize signs.
#[test]
fn every_window_control_icon_is_large_enough_to_carry_its_sign() {
    use rekindle_types::dto::skin_action::SkinAction as A;
    use rekindle_types::dto::skin_tree::NodeGlyph;
    let mut drawn = 0;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let Some(flow) = &shell.reflow else { continue };
            let mut by_id = BTreeMap::new();
            index(&shell.root, &mut by_id);
            for r in flow.nodes.iter().filter(|r| r.show == ReflowShow::Icon) {
                let n = by_id[r.id.as_str()];
                let caption = n
                    .triggers
                    .iter()
                    .any(|t| matches!(t.run, A::Close | A::Minimize | A::Maximize));
                if let (true, Some(art)) = (caption, &r.art) {
                    drawn += 1;
                    assert!(
                        art.normal.width >= 8 && art.normal.height >= 8,
                        "{} {:?} {}: a {}x{} window control icon",
                        pack.id,
                        shell.window,
                        r.id,
                        art.normal.width,
                        art.normal.height
                    );
                }
            }
        }
    }
    assert!(drawn > 20, "only {drawn} window control icons checked");
    let pack = builtin::PACKS.iter().find(|p| p.id == "xslimfire").unwrap();
    let canonical = validate::run(pack.bytes).unwrap();
    let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
    let chat = sheet
        .shells
        .iter()
        .find(|s| s.popup.is_none() && format!("{:?}", s.window) == "Chat")
        .and_then(|s| s.reflow.as_ref())
        .unwrap();
    let glyph = |id: &str| chat.nodes.iter().find(|r| r.id == id).and_then(|r| r.glyph);
    assert_eq!(glyph("CloseBox"), Some(NodeGlyph::WindowClose));
    assert_eq!(glyph("MinimizeBox"), Some(NodeGlyph::WindowMinimize));
}

/// Linux skc41: Classic's reflowed buddy list drew "Rekindle Tools Help" as
/// words with no press (its `FileMenu` part, which holds `menu:file`, was
/// omitted under its drawn `XfireMenuText`). In every served flow each node
/// whose own press opens a menu is drawn pressable: as a control, or as a
/// cover over a drawn node.
#[test]
fn every_menu_title_is_served_pressable_with_its_menu() {
    use rekindle_types::dto::skin_action::SkinAction as A;
    let mut titles = 0;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let Some(flow) = &shell.reflow else { continue };
            let served: BTreeMap<&str, _> = flow.nodes.iter().map(|r| (r.id.as_str(), r)).collect();
            let mut stack: Vec<(&ShellNode, Option<&ShellNode>)> =
                shell.root.iter().map(|n| (n, None)).collect();
            while let Some((n, parent)) = stack.pop() {
                stack.extend(n.children.iter().map(|c| (c, Some(n))));
                let opens = n
                    .triggers
                    .iter()
                    .any(|t| t.on.pointer() && matches!(t.run, A::Menu(_)));
                let r = served[n.id.as_str()];
                if !opens || r.section == rekindle_types::dto::skin_reflow::ReflowSection::Frame {
                    continue;
                }
                titles += 1;
                let at = format!("{} {:?} {}", pack.id, shell.window, n.id);
                match r.show {
                    ReflowShow::Text | ReflowShow::Icon => {}
                    ReflowShow::Cover => {
                        let p = parent.map(|p| served[p.id.as_str()].show);
                        assert!(
                            matches!(
                                p,
                                Some(ReflowShow::Text | ReflowShow::Icon | ReflowShow::Group)
                            ),
                            "{at}: a cover over a node drawn {p:?}"
                        );
                    }
                    other => panic!("{at}: a menu title served {other:?}"),
                }
                assert!(r.label.is_some(), "{at}: a menu title without words");
            }
        }
    }
    assert!(titles > 30, "only {titles} menu titles checked");
}

/// The popups' half (Linux skc42: StealthX's `MainMenuPopup` rail, which
/// holds its buddy list's menu titles): a popup lays authored, so each menu
/// title there opens its menu by its own press or through a part of it.
#[test]
fn every_popup_menu_title_opens_its_menu() {
    use rekindle_types::dto::skin_action::SkinAction as A;
    let opens = |n: &ShellNode| {
        n.triggers
            .iter()
            .any(|t| t.on.pointer() && matches!(t.run, A::Menu(_)))
    };
    let mut titles = Vec::new();
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_some()) {
            let mut stack: Vec<&ShellNode> = shell.root.iter().collect();
            while let Some(n) = stack.pop() {
                stack.extend(n.children.iter());
                if n.role != NodeRole::MenuTitle {
                    continue;
                }
                let at = format!("{} {:?}", pack.id, shell.popup);
                assert!(
                    opens(n)
                        || n.children
                            .iter()
                            .any(|c| c.role == NodeRole::Part && opens(c)),
                    "{at} {}: a menu title that opens no menu",
                    n.id
                );
                titles.push(format!("{at} {}", n.id));
            }
        }
    }
    assert!(
        titles.iter().any(|t| t.starts_with("stealthx")),
        "no StealthX popup menu title checked: {titles:?}"
    );
}

/// Linux skc45: Classic's, Onyx's, Space Cowboy's and Simple X's compact
/// buddy lists showed only the Communities tab. Their Friends, Servers and
/// Downloads captions were omitted as text layers of their tabs, and an
/// omitted node takes its subtree (`SkinTreeWindow` `Children`): the tabs
/// went with them. No node is served omitted while it holds a node served
/// shown, and every tab is reached through shown ancestors.
#[test]
fn no_omitted_node_takes_a_shown_node_with_it() {
    use rekindle_types::dto::skin_reflow::ReflowNode;
    use rekindle_types::dto::skin_tree_role::ViewKey;
    let mut tabs = 0;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let Some(flow) = shell.reflow.as_ref() else {
                continue;
            };
            let served: BTreeMap<&str, &ReflowNode> =
                flow.nodes.iter().map(|r| (r.id.as_str(), r)).collect();
            let omitted = |n: &ShellNode| {
                served
                    .get(n.id.as_str())
                    .is_some_and(|r| r.show == ReflowShow::None)
            };
            let mut views = Vec::new();
            let mut stack: Vec<(&ShellNode, Option<String>)> =
                shell.root.iter().map(|n| (n, None)).collect();
            while let Some((n, hidden_by)) = stack.pop() {
                let at = format!("{} {:?} {}", pack.id, shell.window, n.id);
                if let Some(by) = &hidden_by {
                    assert!(omitted(n), "{at}: shown, but its ancestor {by} is omitted");
                }
                if let NodeRole::Tab(view) = n.role {
                    assert!(hidden_by.is_none() && !omitted(n), "{at}: a tab not shown");
                    views.push(view);
                    tabs += 1;
                }
                let by = hidden_by.or_else(|| omitted(n).then(|| n.id.clone()));
                stack.extend(n.children.iter().map(|c| (c, by.clone())));
            }
            // The compact checks' rule (`reflow_faults.ts`): a buddy list
            // with tabs has the Friends and Communities tabs.
            if shell.window == rekindle_types::dto::skin_layout::SkinWindow::Main
                && !views.is_empty()
            {
                for want in [ViewKey::Friends, ViewKey::Communities] {
                    assert!(
                        views.contains(&want),
                        "{} Main: no {want:?} tab in {views:?}",
                        pack.id
                    );
                }
            }
        }
    }
    assert!(tabs >= 16, "only {tabs} tabs checked");
}

/// Linux skc45: Onyx's, Alloy's and Simple X's reflowed group chats wrapped
/// their window controls under the title: the pack nests them in its
/// `MenuBar`, and the menus and controls wrapped together. Every window
/// control is served in the Controls section, which the title row lays as
/// one unwrapped cluster at its end; the menus stay in Title.
#[test]
fn every_window_control_is_served_in_the_title_rows_controls() {
    use rekindle_types::dto::skin_reflow::ReflowSection as S;
    let mut controls = 0;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let p = crate::package::read(&canonical.bytes).unwrap();
        let m = crate::manifest::served(&p).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let Some(flow) = &shell.reflow else { continue };
            let tree = m.windows[&shell.window].tree.as_ref().unwrap();
            let mut stack: Vec<&SkinNode> = tree.root.iter().collect();
            while let Some(n) = stack.pop() {
                stack.extend(n.children.iter());
                let Some(r) = flow.nodes.iter().find(|r| r.id == n.id) else {
                    continue;
                };
                let at = format!("{} {:?} {}", pack.id, shell.window, n.id);
                if super::window_control(n) && r.section != S::Frame {
                    assert_eq!(
                        r.section,
                        S::Controls,
                        "{at}: a window control outside the controls"
                    );
                    controls += 1;
                } else if n.role == NodeRole::MenuTitle {
                    assert_ne!(
                        r.section,
                        S::Controls,
                        "{at}: a menu title among the window controls"
                    );
                }
            }
        }
    }
    assert!(controls >= 30, "only {controls} window controls checked");
}
