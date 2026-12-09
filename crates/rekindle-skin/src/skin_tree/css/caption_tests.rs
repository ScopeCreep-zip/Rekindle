//! Check element and paint bounds from the CSS the Host actually serves.

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_tree::{SkinNode, SkinTree};

use super::super::{
    target::{self, title::window_control},
    test_support::css_len,
};
use crate::{builtin, conform, images, package, shape};

fn rule<'a>(css: &'a str, selector: &str) -> Option<&'a str> {
    css.split_once(&format!("  {selector} {{\n"))?
        .1
        .lines()
        .next()
}

fn prop<'a>(rule: &'a str, property: &str) -> Option<&'a str> {
    rule.split(';').rev().find_map(|pair| {
        let (name, value) = pair.split_once(':')?;
        (name.trim() == property).then(|| value.trim())
    })
}

fn edges(value: Option<&str>) -> [i32; 4] {
    value.map_or([0; 4], |value| {
        value
            .split_whitespace()
            .map(|part| part.strip_suffix("px").unwrap().parse().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap()
    })
}

fn axis_box(
    decls: &str,
    parent: i32,
    (start, end, length): (&str, &str, &str),
    (before, after): (i32, i32),
) -> (i32, i32) {
    let px = |property| prop(decls, property).map(|v| css_len(v, parent).unwrap().px().unwrap());
    let (start, end) = (px(start), px(end));
    let length =
        px(length).unwrap_or_else(|| parent - start.unwrap() - end.unwrap() - before - after);
    let start = start.map_or_else(|| parent - end.unwrap() - after - length, |x| x + before);
    (start, length)
}

fn caption_boxes(css: &str, node: &SkinNode, parent: [i32; 4], at: &str) -> ([i32; 4], [i32; 4]) {
    let selector = format!(
        ".app-frame[data-skin-window=\"{at}\"] [data-skin-node=\"{}\"]",
        node.id
    );
    let decls = rule(css, &selector).unwrap();
    assert_ne!(prop(decls, "pointer-events"), Some("none"), "{selector}");
    if let Some(pseudo) = rule(css, &format!("{selector}::before")) {
        assert_eq!(prop(pseudo, "pointer-events"), Some("none"), "{selector}");
    }
    let [mt, mr, mb, ml] = edges(prop(decls, "margin"));
    let (x, w) = axis_box(decls, parent[2], ("left", "right", "width"), (ml, mr));
    let (y, h) = axis_box(decls, parent[3], ("top", "bottom", "height"), (mt, mb));
    let element = [parent[0] + x, parent[1] + y, w, h];
    let paint =
        rule(css, &format!("{selector}::after")).filter(|paint| prop(paint, "inset").is_some());
    let [top, right, bottom, left] = paint.map_or_else(
        || edges(prop(decls, "border-width")),
        |paint| {
            assert_eq!(prop(paint, "pointer-events"), Some("none"), "{selector}");
            edges(prop(paint, "inset"))
        },
    );
    let art = [
        element[0] + left,
        element[1] + top,
        w - left - right,
        h - top - bottom,
    ];
    (element, art)
}

fn parent_of(node: &SkinNode, boxes: &[(&SkinNode, [i32; 4])], frame: [i32; 4]) -> [i32; 4] {
    boxes
        .iter()
        .find_map(|(parent, rect)| {
            parent
                .children
                .iter()
                .any(|child| child.id == node.id)
                .then_some(*rect)
        })
        .unwrap_or(frame)
}

fn check(tree: &SkinTree, css: &str, (w, h): (i32, i32), pack: &str, window: SkinWindow) -> usize {
    let at = shape::css::window_attr(window);
    let frame = super::super::titles::laid_window(tree.outsets, (w, h));
    let boxes = tree.boxes(w, h);
    let mut checked = 0;
    for &(node, authored) in boxes.iter().filter(|(node, _)| window_control(node)) {
        let parent = parent_of(node, &boxes, frame);
        let (element, art) = caption_boxes(css, node, parent, at);
        let served = node.target.map_or(authored, |t| target::outer(authored, t));
        assert_eq!(element, served, "{pack} {at} {} at {w}x{h}", node.id);
        assert_eq!(art, authored, "{pack} {at} {} at {w}x{h}", node.id);
        checked += 1;
    }
    checked
}

#[test]
fn every_builtin_caption_element_matches_its_target_and_keeps_its_art() {
    let packs = builtin::PACKS.map(|p| (p.id, p.bytes, format!("builtin:{}", p.id)));
    let alternate = builtin::find(conform::SOURCE).unwrap().1.bytes;
    let mut checked = 0;
    for (id, bytes, address) in
        packs
            .into_iter()
            .chain([(conform::ID, alternate, conform::address().to_owned())])
    {
        let package = package::read(bytes).unwrap();
        let (manifest, made) = conform::served(bytes, &package, &address).unwrap();
        let mut files = images::validate(&package, &manifest).unwrap();
        files.extend(made);
        let (_, sheets) = shape::css::frame_parts(&manifest, &files, "x").unwrap();
        for sheet in sheets.into_iter().filter(|s| s.popup.is_none()) {
            let window = sheet.window;
            let layout = &manifest.windows[&window];
            let tree = layout.tree.as_ref().unwrap();
            let min = shape::authored_minimum(window, layout).unwrap();
            let max = shape::max_window(window, layout).unwrap();
            let app = match window {
                SkinWindow::Main => (320, 650),
                SkinWindow::Chat => (480, 550),
                SkinWindow::Community => (900, 650),
            };
            let hints = layout.size_hints;
            let preferred = (
                hints.default_width.unwrap_or(app.0),
                hints.default_height.unwrap_or(app.1),
            );
            for (w, h) in [min, app, (app.0 * 3 / 2, app.1 * 3 / 2), preferred] {
                let w = i32::from(w.clamp(min.0, max.0.unwrap_or(u16::MAX)));
                let h = i32::from(h.clamp(min.1, max.1.unwrap_or(u16::MAX)));
                checked += check(tree, &sheet.css, (w, h), id, window);
            }
        }
    }
    assert!(checked > 0);
}
