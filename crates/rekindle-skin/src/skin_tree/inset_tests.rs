//! An InfoView's top inset (`inset.rs` `view_top`) over every built-in's
//! windows and the popups they launch, laid at the window's served minimum.

use rekindle_types::dto::skin::WindowLayout;
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode};

use super::titles::{laid_window, place, popup_window};
use crate::{builtin, conform, package};

/// One laid InfoView: pack, window, popup, id, box, served top inset.
#[derive(Debug)]
struct Laid {
    at: String,
    id: String,
    area: [i32; 4],
    top: u16,
}

fn infoviews(nodes: &[SkinNode], parent: [i32; 4], at: &str, out: &mut Vec<Laid>) {
    for n in nodes {
        let b = place(n, parent);
        if n.role == NodeRole::InfoView {
            out.push(Laid {
                at: at.to_owned(),
                id: n.id.clone(),
                area: b,
                top: n.inset.map_or(0, |i| i.top),
            });
        }
        infoviews(&n.children, b, at, out);
    }
}

fn laid_of(id: &str, window: &str, layout: &WindowLayout, out: &mut Vec<Laid>) {
    if let Some(tree) = &layout.tree {
        let at = laid_window(tree.outsets, super::target::window(layout));
        infoviews(&tree.root, at, &format!("{id} {window}"), out);
    }
    for (name, popup) in &layout.popups {
        let at = laid_window(popup.tree.outsets, popup_window(popup, layout.min_height));
        infoviews(
            &popup.tree.root,
            at,
            &format!("{id} {window} popup {name}"),
            out,
        );
    }
}

/// Every InfoView every built-in serves, in any window or popup.
fn every_infoview() -> Vec<Laid> {
    fn collect(pack: &builtin::Builtin, address: &str, id: &str, out: &mut Vec<Laid>) {
        let package = package::read(pack.bytes).unwrap();
        let (manifest, _) = conform::served(pack.bytes, &package, address).unwrap();
        for (window, layout) in &manifest.windows {
            laid_of(id, &format!("{window:?}"), layout, out);
        }
    }

    let mut out = Vec::new();
    for (index, pack) in builtin::PACKS.iter().enumerate() {
        collect(pack, builtin::address(index), pack.id, &mut out);
    }
    let (_, source) = builtin::find(conform::SOURCE).unwrap();
    collect(source, conform::address(), conform::ID, &mut out);
    out
}

/// The side toggle must leave the authored chat pane clear, while an
/// actual top control keeps its clearance.
#[test]
fn popup_chat_infoview_preserves_its_authored_top() {
    let all = every_infoview();
    assert_top(
        &all,
        "symbiosis Chat popup ChatInfoViewPopup",
        "ChatInfoContent",
        0,
    );
    assert_top(
        &all,
        "builtin:symbiosis-access Chat popup ChatInfoViewPopup",
        "ChatInfoContent",
        0,
    );
    assert_top(&all, "onyx Main popup InfoPopup", "InfoView", 38);
    for pane in &all {
        assert!(2 * i32::from(pane.top) <= pane.area[3], "{pane:?}");
    }
}

#[test]
fn popup_community_infoview_preserves_its_authored_top() {
    let all = every_infoview();
    assert_top(
        &all,
        "symbiosis Community popup ChatInfoViewPopup",
        "ChatInfoContent",
        0,
    );
}

fn assert_top(all: &[Laid], popup: &str, node: &str, expected: u16) {
    let pane = all
        .iter()
        .find(|pane| pane.at == popup && pane.id == node)
        .unwrap_or_else(|| panic!("no {node} in {popup}"));
    assert_eq!(pane.top, expected, "{pane:?}");
}
