//! The menu art roles one skin format serves (plan item 14 (e), menu audit
//! §4): the shell's menus read `--skin-menu-panel-image`,
//! `--skin-menu-highlight-image` and `--skin-menu-separator-image` (each a
//! `url()`, present only when the pack draws that role) and
//! `--skin-menu-check-mark`, `--skin-menu-radio-mark`,
//! `--skin-menu-arrow-mark` (content values). Each image is found by role,
//! never by pack: the menu bar's own ground is the panel, a menu title's
//! hover (else pressed) art is the highlight, and a divider tile in the
//! menu bar is the separator. The marks are the format's central defaults
//! (no built-in binds dropdown check, radio or cascade art).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use rekindle_types::dto::skin::{RegionState, SkinManifest};
use rekindle_types::dto::skin_tree::{NodePieces, NodeRole, PieceSlot, SkinNode};

use crate::regions::css::href;
use crate::regions::css::scope::skin_layer;

/// The marks every skin serves.
const MARKS: [(&str, &str); 3] = [
    ("--skin-menu-check-mark", "\"\\2713\""),
    ("--skin-menu-radio-mark", "\"\\25CF\""),
    ("--skin-menu-arrow-mark", "\"\\25B8\""),
];

/// The piece a role's art fills with (its middle, else its first).
fn piece(pieces: &NodePieces) -> Option<&str> {
    pieces
        .get(&PieceSlot::Middle)
        .or_else(|| pieces.values().next())
        .map(|p| p.image.as_str())
}

#[derive(Default)]
struct Found<'a> {
    panel: Option<&'a str>,
    highlight: Option<&'a str>,
    separator: Option<&'a str>,
}

fn walk<'a>(nodes: &'a [SkinNode], in_bar: bool, in_title: bool, found: &mut Found<'a>) {
    for n in nodes {
        let art = n.paint_art();
        if n.role == NodeRole::MenuBar && found.panel.is_none() {
            found.panel = art.and_then(|a| piece(&a.normal));
        }
        let title = in_title || n.role == NodeRole::MenuTitle;
        if title && found.highlight.is_none() {
            found.highlight = art.and_then(|a| {
                a.states
                    .get(&RegionState::Hover)
                    .or_else(|| a.states.get(&RegionState::Down))
                    .and_then(piece)
            });
        }
        if in_bar && n.role == NodeRole::Decor && found.separator.is_none() {
            found.separator = art.and_then(|a| piece(&a.normal));
        }
        walk(
            &n.children,
            in_bar || n.role == NodeRole::MenuBar,
            title,
            found,
        );
    }
}

/// The rule of `m`'s menu art roles, its images under `base`, in the skin
/// layer on the skinned windows' roots only ([`skin_layer`]): a pack's art
/// never reaches Settings or another unskinned window (plan E7.7).
#[must_use]
pub fn root_css(m: &SkinManifest, images: &BTreeMap<String, Vec<u8>>, base: &str) -> String {
    let mut found = Found::default();
    for layout in m.windows.values() {
        if let Some(tree) = &layout.tree {
            walk(&tree.root, false, false, &mut found);
        }
    }
    let mut decls = String::new();
    for (name, image) in [
        ("--skin-menu-panel-image", found.panel),
        ("--skin-menu-highlight-image", found.highlight),
        ("--skin-menu-separator-image", found.separator),
    ] {
        if let Some(url) = image.and_then(|i| href(base, i, images)) {
            let _ = writeln!(decls, "    {name}: url(\"{url}\");");
        }
    }
    for (name, mark) in MARKS {
        let _ = writeln!(decls, "    {name}: {mark};");
    }
    skin_layer(&decls)
}
