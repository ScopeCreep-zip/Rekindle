use rekindle_types::dto::skin::{SkinManifest, SkinWindow, WindowLayout};
use rekindle_types::dto::skin_tree::{NodeRole, SkinTree, SlotKey};

use super as target;
use crate::{builtin, conform, manifest, package, shape, skin_tree::popup};

fn contains(frame: [i32; 4], area: [i32; 4]) -> bool {
    (0..2).all(|i| area[i] >= frame[i] && area[i] + area[i + 2] <= frame[i] + frame[i + 2])
}

fn cases(window: SkinWindow, layout: &WindowLayout) -> Vec<(&'static str, (i32, i32))> {
    let served = target::window(layout);
    let mut cases = vec![("served", served), ("large", (1350, 975))];
    if let Some((w, h)) = shape::authored_minimum(window, layout) {
        cases.push(("authored", (i32::from(w), i32::from(h))));
    }
    cases
}

fn check(context: &str, tree: &SkinTree, (w, h): (i32, i32), failures: &mut Vec<String>) -> usize {
    let boxes = tree.boxes(w, h);
    let window = [0, 0, w, h];
    let slots: Vec<_> = boxes
        .iter()
        .filter(|(n, _)| n.role == NodeRole::Slot(SlotKey::ChatArea))
        .map(|(_, b)| *b)
        .collect();
    let o = tree.outsets;
    let [left, top, right, bottom] = [o.left, o.top, o.right, o.bottom].map(i32::from);
    let frame = [left, top, w - left - right, h - top - bottom];
    let mut checked = 0;
    for (node, art) in &boxes {
        let area = node.target.map_or(*art, |t| {
            let mut area = target::outer(*art, t);
            // Borders grow with the span. Pointer pseudo-elements have fixed dimensions.
            if !node.frame_node() && contains(t.area, [0, 0, t.art[2], t.art[3]]) {
                for i in 2..4 {
                    area[i] += art[i] - t.art[i];
                }
            }
            area
        });
        if !(target::listens(node) || node.target.is_some()) || art[2] <= 0 || art[3] <= 0 {
            continue;
        }
        checked += 1;
        if node.role == NodeRole::Button && !node.frame_node() {
            for &slot in &slots {
                if target::meet(*art, slot).is_none() && target::meet(area, slot).is_some() {
                    failures.push(format!(
                        "{context} {} art={art:?} target={area:?} enters chat slot {slot:?}",
                        node.id
                    ));
                }
            }
        }
        if area[2] <= 0 || area[3] <= 0 || !contains(window, area) || !contains(frame, area) {
            failures.push(format!(
                "{context} {} art={art:?} target={area:?} frame={frame:?}",
                node.id
            ));
        }
    }
    checked
}

fn check_pack(id: &str, manifest: &SkinManifest, failures: &mut Vec<String>) -> String {
    let (mut shells, mut targets) = (0, 0);
    let before = failures.len();
    for (&window, layout) in &manifest.windows {
        let sizes = cases(window, layout);
        if let Some(tree) = &layout.tree {
            shells += 1;
            for &(label, (w, h)) in &sizes {
                let context = format!("{id} {window:?} {label} {w}x{h}");
                targets += check(&context, tree, (w, h), failures);
            }
        }
        for (name, popup) in &layout.popups {
            shells += 1;
            for &(label, (w, h)) in &sizes {
                let frame = popup::frame(popup, u16::try_from(h).unwrap());
                let (w, h) = if label == "large" {
                    (w, h)
                } else {
                    target::window(&frame)
                };
                let context = format!("{id} {window:?} popup {name} {label} {w}x{h}");
                targets += check(&context, &popup.tree, (w, h), failures);
            }
        }
    }
    assert!(shells > 0 && targets > 0, "{id}: no press targets checked");
    format!(
        "{id}: {shells} shells, {targets} targets, {} failures",
        failures.len() - before
    )
}

#[test]
fn builtin_press_targets_fit_their_frames() {
    let mut failures = Vec::new();
    let mut results = Vec::new();
    for pack in &builtin::PACKS {
        let archive = package::read(pack.bytes).unwrap();
        let manifest = manifest::served(&archive).unwrap();
        results.push(check_pack(pack.id, &manifest, &mut failures));
    }
    let (_, pack) = builtin::find(conform::SOURCE).unwrap();
    let archive = package::read(pack.bytes).unwrap();
    let (alternate, _) = conform::served(pack.bytes, &archive, conform::address()).unwrap();
    results.push(check_pack(conform::ID, &alternate, &mut failures));
    assert!(
        failures.is_empty(),
        "{} failures\n{}\n{}",
        failures.len(),
        results.join("\n"),
        failures.join("\n")
    );
}

#[test]
fn target_grows_inside_a_frame_narrower_than_the_minimum_press_size() {
    use rekindle_types::dto::skin_tree::TargetRule;

    use crate::skin_tree::{target_tests::button, test_support::fixture_tree};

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
