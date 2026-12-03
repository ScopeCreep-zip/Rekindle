//! One line for a bar's menu titles (critique BL26).

use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode};

/// Lays the menu titles of one bar on one line (BL26): sibling titles the
/// pack anchors at one top are served the shortest one's height once the
/// text boxes are cut (the line every one of them has room for), so the
/// words and the small mark of a row centre on one baseline (Simple X's
/// titles are 18 px tall at Y 100 and its `ToolsMenuText` and
/// `HelpMenuText` are cut to 15 px by the row below; the marked
/// `XfireMenuText`, drawing no words, was not, and its mark sat 1.5 px
/// lower). Run last in the text pass, after every cut.
pub(super) fn one_line(nodes: &mut [SkinNode]) {
    let top = |n: &SkinNode| match &n.y {
        NodeSpan::Fixed {
            at: Anchor::Start(o),
            size,
        } if n.role == NodeRole::MenuTitle => Some((*o, *size)),
        _ => None,
    };
    let mut rows: Vec<(i16, u16)> = Vec::new();
    for (o, h) in nodes.iter().filter_map(top) {
        match rows.iter_mut().find(|(at, _)| *at == o) {
            Some(row) => row.1 = row.1.min(h),
            None => rows.push((o, h)),
        }
    }
    for n in nodes.iter_mut() {
        if let Some((o, was)) = top(n) {
            if let (Some(&(_, h)), NodeSpan::Fixed { size, .. }) =
                (rows.iter().find(|(at, _)| *at == o), &mut n.y)
            {
                *size = h;
                // Its parts keep their boxes (the press art of the title).
                super::pin_children(n, 1, [0, 0, 0, i32::from(was)], [0, 0, 0, i32::from(h)]);
            }
        }
        one_line(&mut n.children);
    }
}
