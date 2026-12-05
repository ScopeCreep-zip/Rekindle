//! Served placement over every built-in, by role (owner rule 2026-12-03:
//! one standard format, every check stated against roles and looped over
//! every pack): a menu title's words lie inside the press its part serves,
//! and every node lies inside its parent's box and the window.

use rekindle_types::dto::skin_action::NodeTrigger;
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, SkinTree};

use crate::{builtin, manifest, package, validate};

/// Every built-in's served trees, windows and popups, by name, each with
/// the window the serve passes lay it in ([`super::titles::each_laid`]).
fn trees() -> Vec<(String, SkinTree, (i32, i32))> {
    let mut out = Vec::new();
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let p = package::read(&canonical.bytes).unwrap();
        let m = manifest::served(&p).unwrap();
        for (w, l) in &m.windows {
            if let Some(tree) = &l.tree {
                let at = super::target::window(l);
                out.push((format!("{} {w:?}", pack.id), tree.clone(), at));
            }
            for (name, popup) in &l.popups {
                let at = super::titles::popup_window(popup, l.min_height);
                out.push((
                    format!("{} {w:?} popup {name}", pack.id),
                    popup.tree.clone(),
                    at,
                ));
            }
        }
    }
    out
}

/// Each node of `tree` laid in `at`, with its box and its ancestors'
/// boxes, nearest first.
fn laid(tree: &SkinTree, at: (i32, i32)) -> Vec<(&SkinNode, [i32; 4], Vec<[i32; 4]>)> {
    let boxes = tree.boxes(at.0, at.1);
    let of = |n: &SkinNode| {
        boxes
            .iter()
            .find(|(m, _)| std::ptr::eq(*m, n))
            .map(|(_, b)| *b)
    };
    let mut out = Vec::new();
    let mut stack: Vec<(&SkinNode, Vec<[i32; 4]>)> =
        tree.root.iter().rev().map(|n| (n, Vec::new())).collect();
    while let Some((n, up)) = stack.pop() {
        let Some(b) = of(n) else { continue };
        let mut mine = vec![b];
        mine.extend(up.iter().copied());
        for c in n.children.iter().rev() {
            stack.push((c, mine.clone()));
        }
        out.push((n, b, up));
    }
    out
}

/// Linux dp50 (B8a): Space Cowboy's last menu title, `HelpMenuText`, a
/// content text, was grown by the text-box pass to its bar's end, 142 px,
/// and drew "Help" at its middle, 60 px past the 30 px press its `HelpMenu`
/// part serves (where the focus ring is drawn). In every built-in window
/// and popup, a content-sized menu title is served no wider than its words
/// ([`super::content::width`]) and starts inside each press part's target.
#[test]
fn every_menu_title_is_as_wide_as_its_words_and_starts_in_its_press() {
    let mut checked = 0;
    let mut found = Vec::new();
    for (at, tree, window) in trees() {
        let nodes = laid(&tree, window);
        for (n, b, _) in &nodes {
            let (Some(fit), Some(label)) = (n.fit, n.label.as_ref()) else {
                continue;
            };
            if n.role != NodeRole::MenuTitle || label.glyph.is_some() {
                continue;
            }
            let words = i32::from(super::content::width(fit, &label.text));
            if b[2] > words {
                found.push(format!(
                    "{at} {}: {} px wide for {words} px of words",
                    n.id, b[2]
                ));
            }
            for c in &n.children {
                let (Some(t), true) = (c.target, c.triggers.iter().any(NodeTrigger::presses))
                else {
                    continue;
                };
                let Some((_, cb, _)) = nodes.iter().find(|(m, _, _)| std::ptr::eq(*m, c)) else {
                    continue;
                };
                let (left, right) = (cb[0] + t.area[0], cb[0] + t.area[0] + t.area[2]);
                checked += 1;
                if b[0] < left || b[0] >= right {
                    found.push(format!(
                        "{at} {}: starts at {} outside {}'s press [{left}, {right})",
                        n.id, b[0], c.id
                    ));
                }
            }
        }
    }
    assert!(checked >= 20, "only {checked} menu presses checked");
    assert_eq!(found.len(), 0, "{found:#?}");
}

/// Linux dp48 (B8b): Onyx's `TabButtonArea` lost its tile's
/// `MinWidth="194"` and was laid 3 px wide, centred; its rows' four 47 px
/// buttons ran on to the window's edge, 5 px past `BottomBar`. In every
/// built-in window and popup, no button runs past the far edge of the
/// button bar or row that holds it, and every button lies inside its
/// window. (A button may start before its row where the pack outdents the
/// row's start, Space Cowboy's `OutdentLeft="2"`, or trims its parent's
/// transparent art edge, Simple X's `ButtonHolder`.)
#[test]
fn no_button_runs_past_its_row_or_the_window() {
    let mut checked = 0;
    let mut found = Vec::new();
    for (at, tree, (w, h)) in trees() {
        let nodes = laid(&tree, (w, h));
        for (n, b, _) in &nodes {
            if matches!(n.role, NodeRole::Button) {
                checked += 1;
                if b[0] < 0 || b[1] < 0 || b[0] + b[2] > w || b[1] + b[3] > h {
                    found.push(format!("{at} {} {b:?} outside the {w}x{h} window", n.id));
                }
            }
            if !matches!(n.role, NodeRole::ButtonRow(_) | NodeRole::ButtonBar) {
                continue;
            }
            let mut stack: Vec<&SkinNode> = n.children.iter().collect();
            let (mut lo, mut hi) = (i32::MAX, i32::MIN);
            while let Some(c) = stack.pop() {
                stack.extend(&c.children);
                if c.role != NodeRole::Button {
                    continue;
                }
                if let Some((_, cb, _)) = nodes.iter().find(|(m, _, _)| std::ptr::eq(*m, c)) {
                    lo = lo.min(cb[0]);
                    hi = hi.max(cb[0] + cb[2]);
                }
            }
            if lo < hi && hi > b[0] + b[2] {
                found.push(format!(
                    "{at} {} ends at {} before its buttons' end {hi}",
                    n.id,
                    b[0] + b[2]
                ));
            }
        }
    }
    assert!(checked >= 100, "only {checked} buttons checked");
    assert_eq!(found.len(), 0, "{found:#?}");
}
