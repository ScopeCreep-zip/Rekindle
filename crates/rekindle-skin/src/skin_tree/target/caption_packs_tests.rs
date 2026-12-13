//! Every built-in pack's caption controls (a `WindowButton`, or a button
//! whose first press minimizes, maximizes or closes the window,
//! [`crate::skin_tree::target::title::window_control`]) in
//! the Chat and Community shells serve full, disjoint press targets inside
//! the window (WCAG 2.2 SC 2.5.8, 24 x 24 CSS px): at the served default
//! size, the authored minimum and a large window.

use crate::skin_tree::{
    target,
    target_tests::button,
    test_support::fixture_tree,
    tests::{fixed, n},
    validate,
};
use crate::{builtin, manifest, package};
use rekindle_types::dto::skin::{SkinWindow, WindowLayout};
use rekindle_types::dto::skin_tree::{NodeRole, TargetRule, WindowButtonKind};

/// The large window every shell is also checked at.
const LARGE: (i32, i32) = (1350, 975);

/// The sizes a shell is checked at: its served default (the pack's
/// default hints, else the served minimum), its authored minimum, and
/// [`LARGE`].
fn sizes(window: SkinWindow, layout: &WindowLayout) -> Vec<(&'static str, (i32, i32))> {
    let min = target::window(layout);
    let hints = layout.size_hints;
    let default = (
        hints.default_width.map_or(min.0, i32::from).max(min.0),
        hints.default_height.map_or(min.1, i32::from).max(min.1),
    );
    let mut out = vec![("served", min), ("default", default)];
    if let Some((w, h)) = crate::shape::authored_minimum(window, layout) {
        out.push(("authored", (i32::from(w), i32::from(h))));
    }
    out.push(("large", LARGE));
    out
}

/// The failures of `layout`'s caption controls laid in `(w, h)`.
fn caption_failures(id: &str, window: SkinWindow, layout: &WindowLayout) -> Vec<String> {
    let Some(tree) = layout.tree.as_ref() else {
        return Vec::new();
    };
    let mut failures = Vec::new();
    for (label, (w, h)) in sizes(window, layout) {
        let buttons: Vec<_> = tree
            .boxes(w, h)
            .into_iter()
            .filter(|(node, art)| {
                crate::skin_tree::target::title::window_control(node) && art[2] > 0 && art[3] > 0
            })
            .map(|(node, art)| {
                let target = node.target.map_or(art, |t| target::outer(art, t));
                (&node.id, art, target)
            })
            .collect();
        for (i, (name, art, target)) in buttons.iter().enumerate() {
            let [x, y, width, height] = *target;
            let at = format!("{id} {window:?} {name} at {label} {w}x{h}");
            if width < 24 || height < 24 {
                failures.push(format!("{at}: short art={art:?} target={target:?}"));
            }
            if x < 0 || y < 0 || x + width > w || y + height > h {
                failures.push(format!("{at}: outside art={art:?} target={target:?}"));
            }
            for (other, _, other_target) in &buttons[..i] {
                if crate::skin_tree::validate::overlap(*target, *other_target) {
                    failures.push(format!(
                        "{at}: target={target:?} overlaps {other} target={other_target:?}"
                    ));
                }
            }
        }
    }
    failures
}

#[test]
fn every_pack_serves_full_disjoint_caption_targets_in_chat_and_community() {
    let mut failures = Vec::new();
    let mut checked = 0;
    for pack in &builtin::PACKS {
        let package = package::read(pack.bytes).unwrap();
        let manifest = manifest::served(&package).unwrap();
        for window in [SkinWindow::Chat, SkinWindow::Community] {
            if let Some(layout) = manifest.windows.get(&window) {
                checked += 1;
                failures.extend(caption_failures(pack.id, window, layout));
            }
        }
    }
    assert!(checked > 0, "no Chat or Community shell to check");
    assert!(
        failures.is_empty(),
        "{}\n{}",
        failures.len(),
        failures.join("\n")
    );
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

#[test]
fn target_grows_inside_a_frame_narrower_than_the_minimum_press_size() {
    let mut tree = fixture_tree(vec![button("Edge", (0, 0), (10, 10))]);
    tree.outsets.left = 10;
    tree.outsets.right = 10;
    tree.outsets.top = 10;
    tree.outsets.bottom = 10;
    let targets = target::targets(&tree, (38, 44));
    assert_eq!(targets[0].art, [10, 10, 10, 10]);
    assert_eq!(targets[0].area, [10, 10, 18, 24]);
    assert_eq!(targets[0].rule, TargetRule::Spacing);
}
