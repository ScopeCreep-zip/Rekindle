use rekindle_types::dto::{
    skin::SkinWindow,
    skin_tree::{NodeRole, WindowButtonKind},
};

use super::super as target;
use crate::skin_tree::{
    target_tests::button,
    test_support::fixture_tree,
    tests::{fixed, n},
    validate,
};
use crate::{builtin, manifest, package};

#[test]
fn community_caption_targets_fit_in_the_window() {
    for (id, art_size, close_inset) in [("onyx", 15, 22), ("total-chaos", 7, 18)] {
        let (_, builtin) = builtin::find(&format!("builtin:{id}")).unwrap();
        let package = package::read(builtin.bytes).unwrap();
        let manifest = manifest::served(&package).unwrap();
        let layout = &manifest.windows[&SkinWindow::Community];
        let tree = layout.tree.as_ref().unwrap();
        let mut failures = Vec::new();
        let authored = crate::shape::authored_minimum(SkinWindow::Community, layout).unwrap();
        let authored = (i32::from(authored.0), i32::from(authored.1));
        for (w, h) in [target::window(layout), authored, (1350, 975)] {
            let buttons: Vec<_> = tree
                .boxes(w, h)
                .into_iter()
                .filter_map(|(node, art)| {
                    let NodeRole::WindowButton(kind) = node.role else {
                        return None;
                    };
                    assert_eq!(art[2..], [art_size, art_size], "{id}: {}", node.id);
                    if kind == WindowButtonKind::Close {
                        assert_eq!(
                            art[0],
                            w - close_inset,
                            "{id}: Close stays at its original x"
                        );
                    }
                    let target = node.target.map_or(art, |t| target::outer(art, t));
                    Some((&node.id, art, target))
                })
                .collect();
            assert_eq!(buttons.len(), 3, "{id}: all caption controls still exist");
            for (i, (name, art, target)) in buttons.iter().enumerate() {
                let [x, y, width, height] = *target;
                if width < 24 || height < 24 || x < 0 || y < 0 || x + width > w || y + height > h {
                    failures.push(format!("{name} at {w}x{h}: art={art:?}, target={target:?}"));
                }
                for (other, _, other_target) in &buttons[..i] {
                    if crate::skin_tree::validate::overlap(*target, *other_target) {
                        failures.push(format!("{name} overlaps {other} at {w}x{h}"));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{id}: {}", failures.join("\n"));
    }
}

#[test]
fn a_caption_row_takes_two_full_targets_where_both_fit_around_the_art() {
    let mut min = button("min", (217, 0), (9, 5));
    min.role = NodeRole::WindowButton(WindowButtonKind::Minimize);
    let mut close = button("close", (228, 0), (9, 5));
    close.role = NodeRole::WindowButton(WindowButtonKind::Close);
    let title = n("title", NodeRole::ChatTitle, fixed(10, 235), fixed(15, 14));
    let tree = fixture_tree(vec![min, close, title]);
    let laid = target::targets(&tree, (255, 100));
    assert_eq!(laid.len(), 2);
    assert_eq!(laid[0].art, [217, 0, 9, 5]);
    assert_eq!(laid[1].art, [228, 0, 9, 5]);
    assert_eq!(laid[0].area[2..], [24, 24], "{laid:?}");
    assert_eq!(laid[1].area[2..], [24, 24], "{laid:?}");
    assert!(!validate::overlap(laid[0].area, laid[1].area));
}
