use rekindle_types::dto::skin::SkinWindow;

use crate::{builtin, conform, manifest, package, shape};

use super::{target, validate};

#[test]
fn every_builtin_titlebar_has_disjoint_24_pixel_targets() {
    let mut failures = Vec::new();
    let shipped = builtin::PACKS.map(|pack| {
        let package = package::read(pack.bytes).unwrap();
        (pack.id, manifest::served(&package).unwrap())
    });
    let symbiosis = builtin::find(conform::SOURCE).unwrap().1.bytes;
    let accessible = conform::served(
        symbiosis,
        &package::read(symbiosis).unwrap(),
        conform::address(),
    )
    .unwrap()
    .0;
    for (pack, manifest) in shipped.into_iter().chain([(conform::ID, accessible)]) {
        for (&window, layout) in &manifest.windows {
            let Some(tree) = &layout.tree else { continue };
            let min = shape::authored_minimum(window, layout).unwrap();
            let max = shape::max_window(window, layout).unwrap();
            // The dimensions the desktop opens, also used by skins-a11y.
            let app = match window {
                SkinWindow::Main => (320, 650),
                SkinWindow::Chat => (480, 550),
                SkinWindow::Community => (900, 650),
            };
            let preferred = (
                layout.size_hints.default_width.unwrap_or(app.0),
                layout.size_hints.default_height.unwrap_or(app.1),
            );
            for (w, h) in [min, app, (app.0 * 3 / 2, app.1 * 3 / 2), preferred] {
                let w = i32::from(w.max(min.0).min(max.0.unwrap_or(u16::MAX)));
                let h = i32::from(h.max(min.1).min(max.1.unwrap_or(u16::MAX)));
                let controls: Vec<_> = tree
                    .boxes(w, h)
                    .into_iter()
                    .filter(|(n, _)| {
                        target::title::window_control(n) || target::title::menu_control(n)
                    })
                    .map(|(n, art)| (&n.id, art, n.target.map_or(art, |t| target::outer(art, t))))
                    .collect();
                for (i, (id, art, area)) in controls.iter().enumerate() {
                    let [x, y, width, height] = *area;
                    if width < 24
                        || height < 24
                        || x < 0
                        || y < 0
                        || x + width > w
                        || y + height > h
                    {
                        failures.push(format!("{pack} {window:?} {w}x{h} {id}: {area:?}"));
                    }
                    let centre = (2 * art[0] + art[2], 2 * art[1] + art[3]);
                    if !(2 * x <= centre.0
                        && centre.0 <= 2 * (x + width)
                        && 2 * y <= centre.1
                        && centre.1 < 2 * (y + height))
                    {
                        failures.push(format!(
                            "{pack} {window:?} {w}x{h} {id}: {area:?} misses {art:?}"
                        ));
                    }
                    for (other, _, rect) in &controls[..i] {
                        if validate::overlap(*area, *rect) {
                            failures
                                .push(format!("{pack} {window:?} {w}x{h} {id} overlaps {other}"));
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
