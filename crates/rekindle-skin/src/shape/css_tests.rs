//! The frame rules (plan SK0 S2): goldens for xfire-classic's and Total
//! Chaos's main windows, and every built-in's tiles drawn where
//! [`super::super::silhouette`] lays them, at their source size.

use rekindle_types::dto::skin::{SkinManifest, SkinWindow, WindowLayout};
use rekindle_types::dto::skin_tree::PieceSlot;

use super::*;
use crate::shape::silhouette::placed;
use crate::shape::{of_layout, outline_nodes, silhouette, Mask, SCALE_ONE};
use crate::{builtin, images, manifest, package};

const BASE: &str = "skin://localhost/pkg";

fn pack(id: &str) -> (SkinManifest, BTreeMap<String, Vec<u8>>) {
    let (_, b) = builtin::find(id).unwrap();
    let p = package::read(b.bytes).unwrap();
    let m = manifest::parse(&p).unwrap();
    let files = images::validate(&p, &m).unwrap();
    (m, files)
}

/// The tile rules of `window` in `css`, in slot order, each image's href
/// replaced by its package path so a golden reads as the layout.
fn slots(id: &str, window: SkinWindow) -> Vec<String> {
    let (m, files) = pack(id);
    let css = frame_css(&m, &files, BASE).unwrap();
    let root = format!(
        "  .app-frame[data-skin-window=\"{}\"] > .skin-frame > :nth-child(",
        window_attr(window)
    );
    let mut out = Vec::new();
    for (n, chunk) in css.split(&root).skip(1).enumerate() {
        let (slot, body) = chunk.split_once(") {\n    ").unwrap();
        assert_eq!(slot, (n + 1).to_string(), "slots are numbered in order");
        let mut body = body.split_once("\n  }").unwrap().0.to_owned();
        for (path, bytes) in &files {
            let h = format!("{BASE}/{}.", blake3::hash(bytes).to_hex());
            if let Some(at) = body.find(&h) {
                let end = at + body[at..].find('"').unwrap();
                body.replace_range(at..end, path.trim_start_matches("assets/frame/main/"));
            }
        }
        out.push(body);
    }
    out
}

/// Plan SK2-P5 fix 1: Classic's frame pieces are its tree's `MainTitleBar`,
/// `MiddleBevel` and `BaseBoard` art, drawn once by those nodes where the
/// pack lays them (14…W−27, inside `InnerBevel`, 10…W−25); the frame layer
/// lays none of them again at the window's edges (it laid the title bar's
/// caps at 0 and W−70 over the tree's at 14 and W−97).
#[test]
fn xfire_classic_main_golden() {
    let got = slots("builtin:xfire-classic", SkinWindow::Main);
    assert!(got.is_empty(), "{got:#?}");
}

/// Plan SK2 lead decision 27, the fix-1 rule for the row stack: Total
/// Chaos's five rows are its tree's tiles (`MainTitleBar`, `AdBar`,
/// `MenuBar`, `Content`, `BottomBar`), each drawn once by its node in its
/// own box; the frame layer lays none of them again at the window's edges
/// (it laid `row4-*` at end 0, 5 px above the tree's clipped `BottomBar`).
#[test]
fn total_chaos_main_golden() {
    let got = slots("builtin:total-chaos", SkinWindow::Main);
    assert!(got.is_empty(), "{got:#?}");
}

#[test]
fn symbiosis_frame_keeps_its_content_insets_and_info_view_tab_cut() {
    let (m, files) = pack("builtin:symbiosis");
    let css = frame_css(&m, &files, BASE).unwrap();
    assert!(css.starts_with("@layer shape {\n"));
    // SK2: the content is the views node's box (`XfireView`
    // `Y="Tabs.Bottom+1"` IndentRight 18 IndentBottom 91 IndentLeft 5,
    // `MainWindow.xml:125`): top 185 + 51 + 1 = 237, right 5 + the Infoview
    // strip's 13 px outset = 18, bottom 91, left 5.
    assert!(css.contains(
        "  .app-frame[data-skin-window=\"main\"] {\n    border: 0;\n    border-radius: 0;\n    border-image: none;\n    position: relative;\n    isolation: isolate;\n    padding: 237px 18px 91px 5px;\n    background: var(--color-xfire-bg-dark) content-box;\n"
    ));
    // The tree paints the tab flush with the window's right edge.
    let main = m
        .windows
        .get(&SkinWindow::Main)
        .expect("Symbiosis main layout");
    assert!(
        main.tiles
            .iter()
            .all(|tile| { !tile.image.ends_with("/decor-maininfoviewbutton.png") }),
        "Symbiosis's frame still paints the info-view tab"
    );
    let tree = main.tree.as_ref().expect("Symbiosis main tree");
    let (width, height) = (399_u16, 555_u16);
    let (tab, bounds) = outline_nodes(tree, width.into(), height.into())
        .into_iter()
        .find(|(node, _)| node.id == "MainInfoViewButton")
        .expect("Symbiosis info-view tab in the native outline");
    assert_eq!(bounds, [386, 220, 13, 115]);
    let normal = &tab.art.as_ref().expect("info-view tab art").normal;
    let piece = normal
        .get(&PieceSlot::Middle)
        .expect("info-view tab normal piece");
    let png = files.get(&piece.image).expect("info-view tab image");
    let mask = Mask::of(&images::decode_png(png).expect("valid info-view tab PNG"));
    assert_eq!((mask.width(), mask.height()), (13, 115));
    assert!(
        (0..115).any(|y| mask.get(12, y)),
        "tab reaches the outer edge"
    );

    let masks = of_layout("windows.main", main, &files).expect("Symbiosis native masks");
    let cut = silhouette(main, &masks, width.into(), height.into(), SCALE_ONE)
        .expect("Symbiosis native cut");
    for dy in 0..mask.height() {
        let y = 220 + dy;
        for (start, end) in mask.runs(dy) {
            for x in (386 + start)..(386 + end) {
                assert!(
                    cut.iter().any(|r| {
                        x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
                    }),
                    "native cut drops info-view tab pixel ({x}, {y})"
                );
            }
        }
    }
}

#[test]
fn xfire_classic_pads_the_content_to_its_side_edges() {
    // SK2: the content is the views node's box (`TabbedControl`,
    // `xfiremainwindow.xml:83`, inside `InnerBevel` at :53). Top: InnerBevel
    // `Y="MainTitleBar.BOTTOM-6"` (the title bar's `MinHeight` 51, spec A6)
    // = 45, plus `Y="Divider.BOTTOM"` (MenuBar 8 + 19, AdArea 60: its frame
    // is 9 + 29 px, raised to `MinHeight` 60, `xfirecomponents.xml:975`;
    // Divider at -4, 18 px: 101) and `IndentTop="TabHeader.height"`
    // (tab_control_base.gif 16 px): 162. Right: 13 + MainRightOuterEdge 9 +
    // 6 = 28. Bottom: `BaseBoard.height-6` (`MinHeight` 68,
    // `xfirecomponents.xml:225`: 62) + `BottomBevel.height-8` (35 px) = 89.
    // Left: LeftOuterEdge 9 + 7 = 16.
    let (m, files) = pack("builtin:xfire-classic");
    let css = frame_css(&m, &files, BASE).unwrap();
    assert!(
        css.contains(
            "  .app-frame[data-skin-window=\"main\"] {\n    border: 0;\n    border-radius: 0;\n    border-image: none;\n    position: relative;\n    isolation: isolate;\n    padding: 162px 28px 89px 16px;\n"
        ),
        "{css}"
    );
}

/// The px value of `prop` in `decls` at an axis of `len` px.
fn eval(decls: &str, prop: &str, len: i64) -> Option<i64> {
    let at = decls
        .find(&format!(" {prop}: "))
        .or_else(|| decls.starts_with(&format!("{prop}: ")).then_some(0))?;
    let v = decls[at..].split_once(": ")?.1.split_once(';')?.0;
    if let Some(px) = v.strip_suffix("px").and_then(|n| n.parse().ok()) {
        return Some(px);
    }
    // calc(Npx + round(down, calc((100% - Mpx) / 2), 1px))
    let n: i64 = v.strip_prefix("calc(")?.split_once("px")?.0.parse().ok()?;
    let m: i64 = v
        .split_once("100% - ")?
        .1
        .split_once("px")?
        .0
        .parse()
        .ok()?;
    Some(n + (len - m).div_euclid(2))
}

/// The element box of a tile along one axis: (start, end).
fn span(decls: &str, (start, end, size): (&str, &str, &str), len: i64) -> (i64, i64) {
    match (
        eval(decls, start, len),
        eval(decls, end, len),
        eval(decls, size, len),
    ) {
        (Some(s), None, Some(w)) => (s, s + w),
        (None, Some(e), Some(w)) => (len - e - w, len - e),
        (Some(s), Some(e), None) => (s, len - e),
        other => panic!("unexpected axis {other:?} in {decls}"),
    }
}

fn every_tile_drawn_where_laid(layout: &WindowLayout, rules: &[String], w: i64, h: i64) {
    let order = paint_order(layout);
    let copies = placed(layout, u32::try_from(w).unwrap(), u32::try_from(h).unwrap());
    for (slot, &i) in order.iter().enumerate() {
        let t = &layout.tiles[i];
        let d = &rules[slot];
        let mine: Vec<_> = copies
            .iter()
            .filter(|(k, _)| *k == i)
            .map(|(_, a)| *a)
            .collect();
        let (x0, x1) = span(d, ("left", "right", "width"), w);
        let (y0, y1) = span(d, ("top", "bottom", "height"), h);
        if let (Some(min_x), Some(min_y)) = (
            mine.iter().map(|a| a.0).min(),
            mine.iter().map(|a| a.1).min(),
        ) {
            let max_x = mine.iter().map(|a| a.0 + a.2).max().unwrap();
            let max_y = mine.iter().map(|a| a.1 + a.3).max().unwrap();
            assert_eq!(
                (x0, x1, y0, y1),
                (min_x, max_x, min_y, max_y),
                "tile {i}: {d}"
            );
        }
        // Drawn at its source size, from the box's top left: never stretched.
        let size = format!(") 0 0 / {}px {}px ", t.width, t.height);
        assert!(d.contains(&size), "tile {i} not at its source size: {d}");
    }
}

#[test]
fn every_builtin_draws_each_tile_where_the_silhouette_lays_it() {
    let mut windows = 0;
    for b in builtin::PACKS {
        let id = format!("{}{}", builtin::PREFIX, b.id);
        let (m, _) = pack(&id);
        for (&window, layout) in &m.windows {
            let rules = slots(&id, window);
            assert_eq!(rules.len(), layout.tiles.len(), "{id} {window:?}");
            let (min_w, min_h) = (i64::from(layout.min_width), i64::from(layout.min_height));
            let o = layout.outsets;
            let ow = i64::from(o.left) + i64::from(o.right);
            let oh = i64::from(o.top) + i64::from(o.bottom);
            for (w, h) in [
                (min_w + ow, min_h + oh),
                (min_w + ow + 333, min_h + oh + 517),
            ] {
                every_tile_drawn_where_laid(layout, &rules, w, h);
            }
            windows += 1;
        }
    }
    assert!(windows >= 8, "the built-ins lay {windows} windows");
}

#[test]
fn the_window_renders_as_many_slots_as_a_layout_may_have() {
    let tsx = include_str!("../../../../src/components/common/SkinFrame.tsx");
    assert!(
        tsx.contains(&format!("const FRAME_TILES = {MAX_FRAME_TILES};")),
        "SkinFrame.tsx FRAME_TILES must equal MAX_FRAME_TILES"
    );
}

#[test]
fn unframed_and_reflowed_skin_windows_keep_square_corners() {
    // Both the unframed authored surface and the reflowed surface use
    // rectangular native input. Paint must reach all four corners.
    let css = include_str!("../../../../src/styles/theme/22-skin-frame.css");
    let rule = concat!(
        ".app-frame:is([data-skin-window], [data-skin-layout=\"reflowed\"]) {\n",
        "    border-radius: 0;\n  }",
    );
    assert!(
        css.contains(rule),
        "22-skin-frame.css must square a shaped window: {css}"
    );
}

/// The pack-laid title strip lays only the windows the pack frames (the
/// desktop's `frame_of`: buddy list and chat, the roots carrying
/// `data-skin-window`), so Settings and the skin editor (an `.app-frame`
/// with no `data-skin-window`) keep the app's titlebar: no title-strip
/// selector of any built-in matches an unframed root, and each names its
/// own window kind (plan SK5: never the bare `[data-skin-window]`).
#[test]
fn the_title_strip_lays_only_framed_windows() {
    let mut strips = 0;
    for b in builtin::PACKS {
        let id = format!("{}{}", builtin::PREFIX, b.id);
        let (m, files) = pack(&id);
        let css = frame_css(&m, &files, BASE).unwrap();
        for sel in css
            .lines()
            .map(str::trim)
            .filter(|l| l.contains(".xfire-titlebar") && (l.ends_with('{') || l.ends_with(',')))
        {
            assert!(
                sel.starts_with(".app-frame[data-skin-window=\"main\"]")
                    || sel.starts_with(".app-frame[data-skin-window=\"chat\"]"),
                "{id}: `{sel}` reaches an unframed window"
            );
            strips += 1;
        }
    }
    assert!(strips > 0, "no built-in lays a title strip");
}

/// Plan SK5 (lead decision): the main strip lays only the buddy list.
/// Symbiosis lays a main strip and no chat strip, so no served title-strip
/// rule may match `data-skin-window="chat"` (its logo tile and 18 x 16
/// window buttons had covered the chat header, over call and video); the
/// chat window keeps the app titlebar inside its pack frame.
#[test]
fn a_main_strip_never_lays_the_chat_window() {
    let (m, files) = pack(&format!("{}symbiosis", builtin::PREFIX));
    assert!(m.windows[&SkinWindow::Main].title.is_some());
    assert!(m
        .windows
        .get(&SkinWindow::Chat)
        .is_none_or(|l| l.title.is_none()));
    let css = frame_css(&m, &files, BASE).unwrap();
    let strips: Vec<&str> = css
        .lines()
        .map(str::trim)
        .filter(|l| l.contains(".xfire-titlebar") && (l.ends_with('{') || l.ends_with(',')))
        .collect();
    assert!(!strips.is_empty(), "symbiosis lays no title strip");
    for sel in strips {
        assert!(
            sel.starts_with(".app-frame[data-skin-window=\"main\"]"),
            "`{sel}` can match the chat window"
        );
    }
}

#[test]
fn every_builtin_tree_serves_its_chrome_in_reflow() {
    for pack in builtin::PACKS {
        let checked = crate::validate::run(pack.bytes).unwrap();
        let sheet = crate::serve::stylesheet(&checked.bytes, &checked.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.reflow.is_some()) {
            let kind = window_attr(shell.window);
            let selector =
                format!("[data-skin-frame=\"{kind}\"] .skin-reflow > .skin-frame > :nth-child(");
            assert!(
                sheet
                    .css
                    .lines()
                    .any(|line| line.contains(&selector) && line.contains("url(")),
                "{} {kind} has no artwork behind the compact flow",
                pack.id
            );
        }
    }
}

#[test]
fn stacked_frame_keeps_its_rows_and_ornaments_in_reflow() {
    let (manifest, files) = pack("builtin:total-chaos");
    let css = frame_css(&manifest, &files, BASE).unwrap();
    let compact: Vec<_> = css
        .lines()
        .filter(|line| line.contains("[data-skin-frame=\"main\"] .skin-reflow > .skin-frame >"))
        .collect();
    for id in ["Title", "AdBar", "MenuBar", "BottomCenter"] {
        let selector = format!("[data-skin-window=\"main\"] [data-skin-node=\"{id}\"] {{");
        let (_, rule) = css.split_once(&selector).unwrap();
        let (rule, _) = rule.split_once('}').unwrap();
        let images: Vec<_> = rule
            .split("url(\"")
            .skip(1)
            .map(|image| image.split_once('"').unwrap().0)
            .collect();
        assert!(!images.is_empty(), "{id} authors no art");
        assert!(
            images
                .iter()
                .all(|url| compact.iter().any(|rule| rule.contains(url))),
            "{id} is missing from the compact frame"
        );
    }
}

#[test]
fn utility_windows_reuse_the_community_frame_tiles_with_room_for_controls() {
    for builtin in builtin::PACKS {
        let p = package::read(builtin.bytes).unwrap();
        let m = manifest::served(&p).unwrap();
        let files = crate::serve::files(&p);
        let css = companion_css(&m, &files, BASE).unwrap();
        let layout = &m.windows[&SkinWindow::Community];
        let (width, height) = min_window(layout).unwrap();
        let (_, _, inset_w, inset_h) = crate::shape::content_area(layout, 0, 0);
        for (role, w, h) in [("settings", 320, 280), ("profile", 250, 240)] {
            let root = format!("[data-skin-companion=\"{role}\"]");
            if layout.tiles.is_empty() {
                assert!(!css.contains(&root), "{}", builtin.id);
                continue;
            }
            let want_w = i64::from(width).max(w - inset_w);
            let want_h = i64::from(height).max(h - inset_h);
            assert!(
                css.contains(&format!(
                    "@media (min-width: {want_w}px) and (min-height: {want_h}px)"
                )),
                "{} {role}",
                builtin.id,
            );
            for slot in 1..=layout.tiles.len() {
                assert!(
                    css.contains(&format!("{root} > .skin-frame > :nth-child({slot})")),
                    "{} {role} tile {slot}",
                    builtin.id,
                );
            }
        }
    }
}
