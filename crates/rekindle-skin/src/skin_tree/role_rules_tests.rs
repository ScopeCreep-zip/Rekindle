//! The #54 role rules (critique triage "A · #54") held over every built-in's
//! every served window and popup, laid at its served minimum: each dynamic
//! name or title is served a nonzero line (T17, T18, BL07, CO17, X01), and
//! each menu title keeps a press over its own box, in one row with its
//! siblings (T14, T20, T21, BL26, H09).

use rekindle_types::dto::skin::{SkinWindow, WindowLayout};
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, SkinTree};

use super::text_box::line_box;
use super::titles::{laid_window, place, popup_window};
use crate::{builtin, serve, validate};

/// A node laid in its window at the minimum: pack, window, node, its box,
/// its parent and its parent's box.
pub(super) struct Laid<'a> {
    pub pack: &'static str,
    pub window: String,
    pub node: &'a SkinNode,
    pub b: [i32; 4],
    pub parent: Option<&'a SkinNode>,
}

fn lay<'a>(
    pack: &'static str,
    window: &str,
    nodes: &'a [SkinNode],
    parent: (Option<&'a SkinNode>, [i32; 4]),
    out: &mut Vec<Laid<'a>>,
) {
    for n in nodes {
        let b = place(n, parent.1);
        out.push(Laid {
            pack,
            window: window.to_owned(),
            node: n,
            b,
            parent: parent.0,
        });
        lay(pack, window, &n.children, (Some(n), b), out);
    }
}

/// Every built-in's served window layouts, each with its pack's id.
pub(super) fn layouts() -> Vec<(&'static str, SkinWindow, WindowLayout)> {
    builtin::PACKS
        .iter()
        .flat_map(|pack| {
            let canonical = validate::run(pack.bytes).unwrap();
            serve::frames(&canonical.bytes, &canonical.address())
                .unwrap()
                .into_iter()
                .map(move |f| (pack.id, f.window, f.layout))
        })
        .collect()
}

/// Every node of `layouts`' trees and popups, laid at its window's minimum.
pub(super) fn laid<'a>(layouts: &'a [(&'static str, SkinWindow, WindowLayout)]) -> Vec<Laid<'a>> {
    let mut out = Vec::new();
    for (pack, window, layout) in layouts {
        let mut trees: Vec<(String, &SkinTree, (i32, i32))> = Vec::new();
        if let Some(t) = layout.tree.as_ref() {
            trees.push((format!("{window:?}"), t, super::target::window(layout)));
        }
        for (name, p) in &layout.popups {
            trees.push((
                format!("{window:?}/{name}"),
                &p.tree,
                popup_window(p, layout.min_height),
            ));
        }
        for (w, t, at) in trees {
            lay(
                pack,
                &w,
                &t.root,
                (None, laid_window(t.outsets, at)),
                &mut out,
            );
        }
    }
    out
}

/// T17, T18, BL07, CO17, X01: every node the shell draws a dynamic name or
/// title in (the user's name, the chat's title, the room's name, the status
/// line) is served a box at least as wide as a few characters and as tall as
/// its line at the window's minimum, so its words are drawn and ellipsize
/// inside it (XGlow's `UserNameField` was 0 px tall: a blank title).
#[test]
fn every_dynamic_name_and_title_is_served_a_line() {
    let layouts = layouts();
    let mut bad = Vec::new();
    let mut seen = 0;
    for l in laid(&layouts) {
        let r = l.node.role;
        if !matches!(
            r,
            NodeRole::NameField | NodeRole::ChatTitle | NodeRole::RoomName | NodeRole::StatusText
        ) {
            continue;
        }
        seen += 1;
        if l.b[2] < 24 || l.b[3] < i32::from(line_box(r)) {
            bad.push(format!(
                "{} {} {} {r:?} {:?}",
                l.pack, l.window, l.node.id, l.b
            ));
        }
    }
    assert!(seen > 20, "{seen} dynamic texts");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Whether boxes `a` and `b` overlap with positive area.
fn meets(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// T14, T20, T21, BL26, H09: every menu title is served a nonzero box and a
/// press that covers it (its own trigger, a part's, or a pressing sibling
/// laid over it), so each title stays with its press target.
#[test]
fn every_menu_title_keeps_its_press_over_its_box() {
    let layouts = layouts();
    let all = laid(&layouts);
    let mut bad = Vec::new();
    let mut seen = 0;
    for l in all.iter().filter(|l| l.node.role == NodeRole::MenuTitle) {
        seen += 1;
        let at = format!("{} {} {} {:?}", l.pack, l.window, l.node.id, l.b);
        if l.b[2] <= 0 || l.b[3] <= 0 {
            bad.push(format!("{at}: no box"));
            continue;
        }
        let own = l.node.presses().next().is_some();
        let over = all.iter().any(|o| {
            o.pack == l.pack
                && o.window == l.window
                && !std::ptr::eq(o.node, l.node)
                && o.node.presses().next().is_some()
                && meets(o.b, l.b)
        });
        if !own && !over {
            bad.push(format!("{at}: no press over it"));
        }
    }
    assert!(seen > 20, "{seen} menu titles");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// BL26, H09: menu titles laid side by side in one bar share their line:
/// siblings whose boxes overlap vertically start on one top and are one
/// height, so their words sit on one baseline.
#[test]
fn sibling_menu_titles_share_their_line() {
    let layouts = layouts();
    let all = laid(&layouts);
    let titles: Vec<&Laid<'_>> = all
        .iter()
        .filter(|l| l.node.role == NodeRole::MenuTitle)
        .collect();
    let mut bad = Vec::new();
    let mut rows = 0;
    for (i, a) in titles.iter().enumerate() {
        for b in &titles[i + 1..] {
            let same = a.pack == b.pack
                && a.window == b.window
                && a.parent.map(|p| p as *const SkinNode) == b.parent.map(|p| p as *const SkinNode);
            let overlap = a.b[1] < b.b[1] + b.b[3] && b.b[1] < a.b[1] + a.b[3];
            if !same || !overlap {
                continue;
            }
            rows += 1;
            if a.b[1] != b.b[1] || a.b[3] != b.b[3] {
                bad.push(format!(
                    "{} {}: {} {:?} and {} {:?}",
                    a.pack, a.window, a.node.id, a.b, b.node.id, b.b
                ));
            }
        }
    }
    assert!(rows > 10, "{rows} title pairs");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
