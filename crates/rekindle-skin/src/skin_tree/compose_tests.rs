//! Plan SK17-6: every built-in's served Community window wears the frame
//! its group-chat window wears (the chat window's), node for node and art
//! for art, on the served shell and on the served frame.

use rekindle_types::dto::skin::SkinWindow;

use super::compose;
use crate::{builtin, manifest, package, serve, validate};

#[test]
fn every_builtin_serves_its_community_window_in_its_chat_windows_frame() {
    let want = SkinWindow::Chat;
    for pack in builtin::PACKS {
        let id = pack.id;
        let c = validate::run(pack.bytes).unwrap();
        let address = c.address();
        let p = package::read(&c.bytes).unwrap();
        let m = manifest::served(&p).unwrap();
        let mut uncomposed = m.clone();
        uncomposed.windows.remove(&SkinWindow::Community);
        assert_eq!(compose::source(&uncomposed), Some(want), "{id}");
        let expect = m.windows.get(&want);
        assert_eq!(
            m.windows.get(&SkinWindow::Community),
            expect,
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
        let layout = expect.unwrap();
        let min = crate::shape::authored_minimum(SkinWindow::Community, layout).unwrap();
        let max = crate::shape::max_size(SkinWindow::Community, min, &layout.size_hints);
        let shell = community.iter().find(|s| s.popup.is_none()).unwrap();
        assert_eq!((shell.min_width, shell.min_height), min, "{id}: minimum");
        assert_eq!((shell.max_width, shell.max_height), max, "{id}: maximum");

        let mut source = of(want);
        let source_shell = source.iter_mut().find(|s| s.popup.is_none()).unwrap();
        // The Community uses the same tree but has no chat call strip.
        assert!(
            shell.call_controls.is_empty(),
            "{id}: community call controls"
        );
        source_shell.call_controls.clear();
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
            if r.tight != c.tight {
                // The different apertures can select different densities.
                // Check the tighter view against the same source before
                // comparing the shells at the Community density.
                let (regular, tight) = if r.tight { (c, &*r) } else { (&*r, c) };
                let mut expected = regular.clone();
                super::reflow::tighten(&mut expected);
                super::reflow_rows::size_nodes(&mut expected, &source_shell.root);
                let tree = layout.tree.as_ref().unwrap();
                let at = super::target::window(layout);
                use super::css::reflow_frame::{extents, tight_tiles};
                expected.stacks = extents(tree, &tight_tiles(tree, at), at);
                assert_eq!(tight, &expected, "{id}: tighter Community or Chat reflow");
                r.clone_from(c);
            }
        }
        // The community InfoView needs room for more sections than a
        // chat InfoView. Its popup keeps the source's tree and placement.
        for (chat, community) in source.iter_mut().zip(&community) {
            if let (Some(chat_popup), Some(community_popup)) = (&mut chat.popup, &community.popup) {
                assert!(community_popup.min_height >= chat_popup.min_height, "{id}");
                chat_popup.min_height = community_popup.min_height;
                chat.min_height = community.min_height;
                chat.floor_height = community.floor_height;
            }
        }
        assert_eq!(community, source, "{id}: shells");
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
        assert_eq!(Some(&layout), expect, "{id}: frame layout");
        // The served masks are the chat layout's masks.
        let want_masks = crate::shape::of_layout("windows", expect.unwrap(), &serve::files(&p))
            .unwrap()
            .into_iter()
            .map(|m| (m.width(), m.height(), m.bits().to_vec(), m.faint().to_vec()))
            .collect::<Vec<_>>();
        let got_masks = masks
            .iter()
            .map(|m| (m.width, m.height, m.bits.clone(), m.faint.clone()))
            .collect::<Vec<_>>();
        assert_eq!(got_masks, want_masks, "{id}: frame masks");
        assert_eq!(masks, frame(want).unwrap().1, "{id}: frame masks");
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
