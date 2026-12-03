//! The order and words of a reflowed window's title strip and composer
//! (Linux skc37): each words drawn once, window controls as icons, and
//! Send after the message field.

use std::collections::BTreeMap;

use rekindle_types::dto::skin_reflow::ReflowShow;
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode};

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
    let mut links = 0;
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
            links += 1;
            assert!(
                actions[first..].iter().all(|r| link(&r.id)),
                "{} {:?}: an action after the site link {}",
                pack.id,
                shell.window,
                actions[first].id
            );
        }
    }
    assert!(links >= 3, "only {links} site links checked");
}
