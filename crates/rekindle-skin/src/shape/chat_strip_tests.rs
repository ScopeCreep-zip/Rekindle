use rekindle_types::dto::skin::SkinWindow;

use super::{height, items, Layout, ACTION_LINE};
use crate::{builtin, conform, manifest, package, shape, validate};

#[test]
fn every_pack_reserves_a_nonoverlapping_group_strip_at_and_below_its_authored_minimum() {
    let source = builtin::find(conform::SOURCE).unwrap().1.bytes;
    let alternate = conform::served(source, &package::read(source).unwrap(), conform::address())
        .unwrap()
        .0;
    let packs = builtin::PACKS.iter().map(|pack| {
        let checked = validate::run(pack.bytes).unwrap();
        let package = package::read(&checked.bytes).unwrap();
        (pack.id, manifest::served(&package).unwrap())
    });
    let mut short = Vec::new();
    for (id, manifest) in packs.chain([("symbiosis-access", alternate)]) {
        let window = SkinWindow::Chat;
        let Some(layout) = manifest.windows.get(&window) else {
            continue;
        };
        let (width, block) = shape::authored_minimum(window, layout).unwrap();
        let (avail, slot) = super::super::sizing::aperture(window, layout, width, block);
        let avail = i32::try_from(avail).unwrap();
        let need =
            i64::from(height(avail, Layout::Authored)) + i64::from(shape::TRANSCRIPT_MINIMUM);
        if slot < need {
            short.push(format!(
                "{id} at {width}x{block}: chat area has {slot}px, needs {need}px"
            ));
        }

        // The compact frame can have a narrower chat area than the tree.
        for area in 160..=avail {
            for layout in [Layout::Authored, Layout::Reflowed] {
                let boxes: Vec<_> = items(area, layout).collect();
                for (i, &(x, y, w)) in boxes.iter().enumerate() {
                    assert!(
                        x >= 0 && x + w <= area && y + ACTION_LINE <= height(area, layout),
                        "{id}: {area}px: {boxes:?}"
                    );
                    for &(other_x, other_y, other_w) in &boxes[..i] {
                        assert!(
                            x >= other_x + other_w
                                || other_x >= x + w
                                || y >= other_y + ACTION_LINE
                                || other_y >= y + ACTION_LINE,
                            "{id}: {area}px: {boxes:?}"
                        );
                    }
                }
            }
        }
    }
    assert!(short.is_empty(), "{}", short.join("\n"));
}
