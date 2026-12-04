//! Plan SK17-6: every built-in's served Community window wears the frame
//! its group-chat window wears (the chat window's), node for node and art
//! for art, on the served shell and on the served frame.

use rekindle_types::dto::skin::{SkinWindow, WindowLayout};

use super::compose;
use crate::{builtin, manifest, package, serve, validate};

/// The built-ins and the window each one's Community window is composed
/// from: Total Chaos lays no chat window (its package holds only `main`),
/// so its Community window falls to its buddy list (plan SK17's order).
const SOURCES: [(&str, SkinWindow); 11] = [
    ("symbiosis", SkinWindow::Chat),
    ("xfire-classic", SkinWindow::Chat),
    ("combat", SkinWindow::Chat),
    ("alloy", SkinWindow::Chat),
    ("onyx", SkinWindow::Chat),
    ("simple-x", SkinWindow::Chat),
    ("spacecowboy", SkinWindow::Chat),
    ("stealthx", SkinWindow::Chat),
    ("total-chaos", SkinWindow::Main),
    ("xglow", SkinWindow::Chat),
    ("xslimfire", SkinWindow::Chat),
];

/// Total Chaos's buddy list lays a full-width ad row, `AdBar`, 60 px tall
/// at y 52 under its 52 px title bar (its package's `main` tree: the title
/// bar 0..52, `AdBar` 52..112, `MenuBar` 112..181, `Content` from 181). The
/// Community window shows no ads, so the composer closes that row: the menu
/// sits on the title bar (y 52), the content starts at 121 and the content
/// aperture's top is 60 px higher. `AdBar` stays where it was, emptied.
/// Spelled out from the pack's numbers, not from the composer's rule.
fn without_ad_row(layout: &mut WindowLayout) {
    use rekindle_types::dto::skin_tree::{Anchor, NodeSpan};
    const AD_ROW: u16 = 60;
    layout.content.top -= AD_ROW;
    for node in &mut layout.tree.as_mut().unwrap().root {
        match (node.id.as_str(), &mut node.y) {
            (
                "MenuBar",
                NodeSpan::Fixed {
                    at: Anchor::Start(top),
                    size: 69,
                },
            ) if *top == 112 => *top = 52,
            ("Content", NodeSpan::Stretch { start, end: 61 }) if *start == 181 => *start = 121,
            ("MainTitleBar" | "AdBar" | "BottomBar", _) => {}
            (id, y) => panic!("total-chaos: an unexpected root {id} at {y:?}"),
        }
    }
}

#[test]
fn every_builtin_serves_its_community_window_in_its_chat_windows_frame() {
    assert_eq!(SOURCES.len(), builtin::PACKS.len());
    for (id, want) in SOURCES {
        let pack = builtin::PACKS.iter().find(|p| p.id == id).unwrap();
        let c = validate::run(pack.bytes).unwrap();
        let address = c.address();
        let p = package::read(&c.bytes).unwrap();
        let m = manifest::served(&p).unwrap();
        let mut uncomposed = m.clone();
        uncomposed.windows.remove(&SkinWindow::Community);
        assert_eq!(compose::source(&uncomposed), Some(want), "{id}");
        // A chat source is worn whole; a buddy list less its own nodes
        // (SKW2, `compose::strip_buddy_list`).
        let mut expect = m.windows.get(&want).cloned();
        if want == SkinWindow::Main {
            let layout = expect.as_mut().unwrap();
            compose::strip_buddy_list(layout.tree.as_mut().unwrap());
            if id == "total-chaos" {
                without_ad_row(layout);
            }
        }
        assert_eq!(
            m.windows.get(&SkinWindow::Community),
            expect.as_ref(),
            "{id}: the Community layout is its source's"
        );

        // The composed shell shares the source's nodes, roles and art.
        // Its window size comes from the Community content aperture.
        let sheet = serve::stylesheet(&c.bytes, &address).unwrap();
        let of = |w: SkinWindow| -> Vec<_> {
            sheet
                .shells
                .iter()
                .filter(|s| s.window == w)
                .cloned()
                .map(|mut s| {
                    s.window = want;
                    s
                })
                .collect()
        };
        let community = of(SkinWindow::Community);
        let layout = expect.as_ref().unwrap();
        let min = crate::shape::authored_minimum(SkinWindow::Community, layout).unwrap();
        let max = crate::shape::max_size(SkinWindow::Community, min, &layout.size_hints);
        let shell = community.iter().find(|s| s.popup.is_none()).unwrap();
        assert_eq!((shell.min_width, shell.min_height), min, "{id}: minimum");
        assert_eq!((shell.max_width, shell.max_height), max, "{id}: maximum");

        let mut source = of(want);
        let source_shell = source.iter_mut().find(|s| s.popup.is_none()).unwrap();
        if want == SkinWindow::Chat {
            (source_shell.min_width, source_shell.min_height) = min;
            (source_shell.max_width, source_shell.max_height) = max;
            // The floor and the flow's budget are each window's own: the
            // Community floor never goes below its content minimum.
            (source_shell.floor_width, source_shell.floor_height) =
                (shell.floor_width, shell.floor_height);
            if let (Some(r), Some(c)) = (
                source_shell.reflow.as_mut(),
                community
                    .iter()
                    .find(|s| s.popup.is_none())
                    .and_then(|s| s.reflow.as_ref()),
            ) {
                r.budget.clone_from(&c.budget);
            }
            // The community InfoView needs room for more sections than a
            // chat InfoView. Its popup keeps the source's tree and placement.
            for (chat, community) in source.iter_mut().zip(&community) {
                if let (Some(chat_popup), Some(community_popup)) =
                    (&mut chat.popup, &community.popup)
                {
                    assert!(community_popup.min_height >= chat_popup.min_height, "{id}");
                    chat_popup.min_height = community_popup.min_height;
                    chat.min_height = community.min_height;
                    chat.floor_height = community.floor_height;
                }
            }
            assert_eq!(community, source, "{id}: shells");
        } else {
            assert_eq!(community.len(), source.len(), "{id}: shells");
        }
        assert!(
            sheet.css.contains("[data-skin-window=\"community\"]"),
            "{id}: the Community window's rules"
        );

        // The served frames: the same layout and tile masks.
        let frames = serve::frames(&c.bytes, &address).unwrap();
        let frame = |w: SkinWindow| {
            frames
                .iter()
                .find(|f| f.window == w)
                .map(|f| (f.layout.clone(), f.masks.clone()))
        };
        assert!(frame(want).is_some(), "{id}");
        let (layout, masks) = frame(SkinWindow::Community).unwrap();
        assert_eq!(Some(&layout), expect.as_ref(), "{id}: frame layout");
        // The masks are the served layout's (`serve::frames` runs
        // `shape::of_layout` on it): a chat source's exactly; a buddy
        // list's less the art of its own nodes, which the strip leaves out
        // of the layout asserted above. The frame tiles' masks lead both.
        let want_masks =
            crate::shape::of_layout("windows", expect.as_ref().unwrap(), &serve::files(&p))
                .unwrap()
                .into_iter()
                .map(|m| (m.width(), m.height(), m.bits().to_vec(), m.faint().to_vec()))
                .collect::<Vec<_>>();
        let got_masks = masks
            .iter()
            .map(|m| (m.width, m.height, m.bits.clone(), m.faint.clone()))
            .collect::<Vec<_>>();
        assert_eq!(got_masks, want_masks, "{id}: frame masks");
        let source_masks = frame(want).unwrap().1;
        let tiles = layout.tiles.len();
        assert_eq!(
            masks[..tiles],
            source_masks[..tiles],
            "{id}: frame tile masks"
        );
        if want == SkinWindow::Chat {
            assert_eq!(masks, source_masks, "{id}: frame masks");
        }
    }
}

/// A pack that lays its own Community window keeps it, and one that lays
/// no window the Community window could wear gets none.
#[test]
fn an_authored_community_window_is_kept_and_nothing_is_invented() {
    let pack = builtin::PACKS.iter().find(|p| p.id == "combat").unwrap();
    let p = package::read(pack.bytes).unwrap();
    let mut m = manifest::served(&p).unwrap();
    let main = m.windows[&SkinWindow::Main].clone();
    m.windows.insert(SkinWindow::Community, main.clone());
    compose::community(&mut m);
    assert_eq!(m.windows[&SkinWindow::Community], main);
    m.windows.clear();
    compose::community(&mut m);
    assert!(m.windows.is_empty());
}
