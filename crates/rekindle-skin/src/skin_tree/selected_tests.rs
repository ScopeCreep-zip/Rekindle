//! T11/T13: a tab shows its chosen look (its Selected art, else its Down
//! art: Xfire's sticky tab buttons) only while its view shows, keyed on
//! the shell's `data-selected`, which SkinTreeWindow sets on the one `Tab`
//! whose view is the tree's shown view (`nodeQueries.ts` `selectedTab`).

use rekindle_types::dto::skin::{RegionState, SkinWindow};
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, SkinTree};

use crate::regions::css::href;
use crate::{builtin, images, manifest, package};

/// Every node under `nodes` with whether it is a tab or inside one.
fn walk<'a>(nodes: &'a [SkinNode], in_tab: bool, out: &mut Vec<(&'a SkinNode, bool)>) {
    for n in nodes {
        let tab = in_tab || matches!(n.role, NodeRole::Tab(_));
        out.push((n, tab));
        walk(&n.children, tab, out);
    }
}

/// Before T11 no rule keyed a tab's art on its view being shown: every tab,
/// the active one and the rest, drew its Normal art, and Symbiosis's
/// Communities clone drew its plate the same while Friends showed (T13).
#[test]
fn only_the_shown_views_tab_draws_its_selected_art() {
    let mut chosen = 0;
    for b in builtin::PACKS {
        let p = package::read(b.bytes).unwrap();
        let (mut m, made) = manifest::served_made(&p).unwrap();
        let mut files = images::validate(&p, &m).unwrap();
        files.extend(made);
        let l = m.windows.remove(&SkinWindow::Main).unwrap();
        let trees: Vec<SkinTree> = l
            .tree
            .clone()
            .into_iter()
            .chain(l.popups.values().map(|p| p.tree.clone()))
            .collect();
        for tree in &trees {
            let css = super::tree_css(".f", tree, &l, &files, "x").unwrap();
            let mut nodes = Vec::new();
            walk(&tree.root, false, &mut nodes);
            for (n, tab) in nodes {
                let id = format!("[data-skin-node=\"{}\"]", n.id);
                let rule = css
                    .lines()
                    .map(str::trim)
                    .zip(css.lines().skip(1).map(str::trim))
                    .find(|(head, _)| {
                        head.contains("[data-selected]")
                            && head.contains(&id)
                            && !head.contains("::after")
                    });
                let set = n
                    .paint_art()
                    .and_then(|a| super::super::state_art::state_set(a, RegionState::Selected));
                match (tab, set, rule) {
                    (true, Some(set), Some((head, decls))) => {
                        let image = set.values().next().unwrap();
                        let url = href("x", &image.image, &files).unwrap();
                        assert!(decls.contains(&url), "{} {}: {head} {decls}", b.id, n.id);
                        if matches!(n.role, NodeRole::Tab(_)) {
                            assert!(
                                head.ends_with(&format!(
                                    "{id}[data-selected]:not([data-state=\"disabled\"]) {{"
                                )),
                                "{head}"
                            );
                        }
                        chosen += 1;
                    }
                    (true, Some(_), None) => panic!("{} {}: no selected art", b.id, n.id),
                    (_, _, Some((head, _))) if !tab || set.is_none() => {
                        panic!("{} {}: a selected rule off a tab: {head}", b.id, n.id)
                    }
                    _ => {}
                }
            }
        }
    }
    // Symbiosis's seven icon tabs, StealthX's rail, Total Chaos's, xSLIMFIRE's, XGlow's...
    assert!(chosen >= 20, "{chosen} tabs draw a selected look");
}
