//! BL22 over every built-in: a worded Communities clone's words sit beside
//! an icon its copied art draws at its start, never over it.

use rekindle_types::dto::skin::{RegionState, SkinWindow};
use rekindle_types::dto::skin_tree::{NodeRole, NodeSpan, SkinNode, ViewKey};

use super::super::cover::{icon_box, state_frame};
use super::super::test_support::pack;
use crate::{builtin, manifest};

fn clones<'a>(nodes: &'a [SkinNode], out: &mut Vec<&'a SkinNode>) {
    for n in nodes {
        if n.role == NodeRole::Tab(ViewKey::Communities) {
            out.push(n);
        }
        clones(&n.children, out);
    }
}

/// StealthX's rail clone copies a tab whose art starts with a bullet (its
/// text tile indents 27 px); before BL22 the words were centred over the
/// whole 109 px box, "Communities" running onto the bullet. Every plain
/// worded clone (no cover, no glyph) whose art draws an icon in its first
/// half now serves a words run that starts past the icon's end; no other
/// clone serves one.
#[test]
fn worded_clones_keep_their_words_off_the_copied_icon() {
    let mut beside = Vec::new();
    for b in builtin::PACKS {
        let package = pack(b.id);
        let mut m = manifest::served(&package).unwrap();
        let l = m.windows.remove(&SkinWindow::Main).unwrap();
        let roots: Vec<&[SkinNode]> = l
            .tree
            .iter()
            .map(|t| t.root.as_slice())
            .chain(l.popups.values().map(|p| p.tree.root.as_slice()))
            .collect();
        for root in roots {
            let mut found = Vec::new();
            clones(root, &mut found);
            for n in found {
                let label = n.label.as_ref().unwrap();
                let plain = label.cover.is_none() && label.glyph.is_none();
                let icon = state_frame(n, &package, RegionState::Normal)
                    .unwrap()
                    .and_then(|(f, dx, _)| icon_box(&f).map(|b| (b, dx)));
                let NodeSpan::Fixed { size: w, .. } = n.x else {
                    continue;
                };
                let at_start = icon.filter(|([l, _, a, _], dx)| {
                    2 * (i32::from(*l) + i32::from(*a) + dx) <= i32::from(w)
                });
                match (plain, at_start, label.words_span) {
                    (true, Some(([l, _, a, _], dx)), Some([start, width])) => {
                        let end = i32::from(l) + i32::from(a) + dx;
                        assert!(
                            i32::from(start) > end,
                            "{} {}: words from {start} over the icon to {end}",
                            b.id,
                            n.id
                        );
                        assert_eq!(start + width, w, "{} {}", b.id, n.id);
                        if let Some(style) = &label.style {
                            let [left, _, across, _] = style.text_box;
                            assert!(left >= start, "{} {}", b.id, n.id);
                            assert!(across > 0 && left + across <= w, "{} {}", b.id, n.id);
                        }
                        beside.push(b.id);
                    }
                    (true, Some(_), None) => {
                        panic!("{} {}: words over the copied icon", b.id, n.id)
                    }
                    (_, _, Some(span)) if !plain || at_start.is_none() => {
                        panic!(
                            "{} {}: a words run {span:?} with no icon to clear",
                            b.id, n.id
                        )
                    }
                    _ => {}
                }
            }
        }
    }
    assert_eq!(beside, ["stealthx"]);
}
