//! Linux crit49 T11-13: the Host's Communities tab (rule N4, a clone of the
//! pack's last tab) drew its art past its own box: the copied tab's parts
//! outdent their art (Onyx's and Space Cowboy's `TabDownloadButton` 4 px a
//! side, `mainwindow.xml:60`/`:34`; Simple X's 2 px, `SimpleX.ini:697`), so
//! Onyx's was cut at x 378 and Space Cowboy's ran past its frame. By role,
//! over every built-in: at the window's served minimum, the clone and
//! every part under it end inside its tab row and inside the window.

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, ViewKey};

use crate::{builtin, manifest, package};

/// Every id under `n`.
fn under(n: &SkinNode, out: &mut Vec<String>) {
    for c in &n.children {
        out.push(c.id.clone());
        under(c, out);
    }
}

#[test]
fn the_communities_tab_and_its_parts_end_inside_its_row_and_window() {
    let (mut checked, mut out) = (0, Vec::new());
    for pack in builtin::PACKS {
        let p = package::read(pack.bytes).unwrap();
        let m = manifest::served(&p).unwrap();
        let layout = &m.windows[&SkinWindow::Main];
        let (w, h) = crate::shape::authored_minimum(SkinWindow::Main, layout).unwrap();
        let (w, h) = (i32::from(w), i32::from(h));
        let trees = std::iter::once((layout.tree.as_ref().unwrap(), (w, h))).chain(
            layout
                .popups
                .values()
                .map(|p| (&p.tree, (i32::from(p.width), h))),
        );
        for (tree, (tw, th)) in trees {
            let boxes = tree.boxes(tw, th);
            for (i, (n, b)) in boxes.iter().enumerate() {
                if n.role != NodeRole::Tab(ViewKey::Communities) {
                    continue;
                }
                checked += 1;
                let mut ids = Vec::new();
                under(n, &mut ids);
                let right = boxes
                    .iter()
                    .filter(|(c, _)| ids.contains(&c.id))
                    .map(|(_, cb)| cb[0] + cb[2])
                    .fold(b[0] + b[2], i32::max);
                let row = boxes[..i]
                    .iter()
                    .rev()
                    .find(|(p, _)| p.children.iter().any(|c| c.id == n.id))
                    .map_or(tw, |(_, pb)| pb[0] + pb[2]);
                let edge = row.min(tw);
                if right > edge {
                    out.push(format!(
                        "{} {}: ends at {right}, row/window edge {edge} ({tw} wide)",
                        pack.id, n.id
                    ));
                }
            }
        }
    }
    assert!(checked >= 8, "{checked} Communities tabs");
    assert_eq!(out, Vec::<String>::new());
}
