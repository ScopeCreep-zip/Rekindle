//! The reflowed flow's rows (ADR 0024), checked over every built-in.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::SkinWindow;

use crate::{builtin, serve, shape, validate};

/// Every built-in's served window shells (no popups), with its pack's id.
fn shells() -> Vec<(&'static str, rekindle_types::dto::skin_tree::SkinShell)> {
    builtin::PACKS
        .iter()
        .flat_map(|pack| {
            let canonical = validate::run(pack.bytes).unwrap();
            let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
            sheet
                .shells
                .into_iter()
                .filter(|s| s.popup.is_none())
                .map(move |s| (pack.id, s))
        })
        .collect()
}

fn flow_at(shell: &rekindle_types::dto::skin_tree::SkinShell) -> super::Flow<'_> {
    super::flow_of(shell.reflow.as_ref().unwrap(), &shell.root)
}

/// Linux crit49 (item 3): Symbiosis's reflowed group chat at 407 x 301
/// scrolled its body 22 px (307 in 285), and at the chat floor the bottom
/// row was cut, while a constant budget test passed. At each window's
/// floor, every built-in's reflowed flow, measured from its served rows,
/// fits the window with no outer scroll and no control cut at the row's
/// edge, and the Host serves that budget for the shell's drift check.
#[test]
fn every_builtin_flow_fits_its_window_floor() {
    let mut short = Vec::new();
    for (pack, shell) in shells() {
        let reflow = shell.reflow.as_ref().unwrap();
        assert_eq!(
            reflow.budget,
            Some(super::served(&flow_at(&shell), shell.floor_width))
        );
        let flow = super::flow_of(reflow, &shell.root);
        let (fw, fh) = shape::window_floor(shell.window);
        let b = flow.budget(i32::from(fw));
        let need = b.height + 2 * flow.inset();
        if need > i32::from(fh) || !b.cut.is_empty() {
            short.push(format!(
                "{pack} {:?} at {fw}x{fh}: needs {need} px, cut {:?}",
                shell.window, b.cut
            ));
        }
    }
    assert_eq!(short, Vec::<String>::new());
}

/// The model reproduces the one reflowed body Linux measured (crit49:
/// Symbiosis's group chat at 407 x 301, body 307 px).
#[test]
fn the_budget_matches_symbiosis_reflowed_group_chat() {
    let (_, shell) = shells()
        .into_iter()
        .find(|(p, s)| *p == "symbiosis" && s.window == SkinWindow::Chat)
        .unwrap();
    let flow = super::flow_of(shell.reflow.as_ref().unwrap(), &shell.root);
    assert_eq!(flow.budget(407).height, 307);
}

/// The floor per window kind is the larger of the smallest built-in
/// authored minimum and the smallest size every built-in's flow is usable
/// in (lead ruling on items 3 and 7).
#[test]
fn every_window_floor_is_the_smallest_usable_size() {
    let mut smallest: BTreeMap<SkinWindow, (u16, u16)> = BTreeMap::new();
    let mut flows = Vec::new();
    for (pack, shell) in shells() {
        let s = smallest
            .entry(shell.window)
            .or_insert((shell.min_width, shell.min_height));
        *s = (s.0.min(shell.min_width), s.1.min(shell.min_height));
        flows.push((pack, shell));
    }
    for (window, (sw, sh)) in smallest {
        let usable = |w: u16| {
            flows
                .iter()
                .filter(|(_, s)| s.window == window)
                .map(|(_, s)| {
                    let flow = super::flow_of(s.reflow.as_ref().unwrap(), &s.root);
                    let b = flow.budget(i32::from(w));
                    (b.cut.is_empty() && super::tabs_on_one_row(&b))
                        .then_some(b.height + 2 * flow.inset())
                })
                .try_fold(0, |m, h| h.map(|h| m.max(h)))
        };
        let (w, h) = (sw..=1600)
            .find_map(|w| usable(w).map(|h| (w, u16::try_from(h).unwrap().max(sh))))
            .unwrap();
        assert_eq!(shape::window_floor(window), (w, h), "{window:?}");
    }
}

/// Linux crit49 T38: at the buddy list's floor the Communities tab stood
/// as a bare glyph among worded tabs. Every built-in's reflowed tab shows
/// its words, the Communities tab "Communities".
#[test]
fn every_reflowed_tab_shows_its_words() {
    use rekindle_types::dto::skin_reflow::ReflowShow;
    use rekindle_types::dto::skin_tree::NodeRole;
    let mut bare = Vec::new();
    let mut communities = 0;
    for (pack, shell) in shells() {
        let flow = flow_at(&shell);
        let mut all = Vec::new();
        let mut stack: Vec<&rekindle_types::dto::skin_tree::ShellNode> =
            shell.root.iter().collect();
        while let Some(n) = stack.pop() {
            all.push(n);
            stack.extend(n.children.iter());
        }
        {
            for n in all {
                let NodeRole::Tab(view) = n.role else {
                    continue;
                };
                let Some(&r) = flow.served.get(n.id.as_str()) else {
                    continue;
                };
                if r.show == ReflowShow::None {
                    continue;
                }
                if r.show != ReflowShow::Text || r.label.as_deref().is_none_or(str::is_empty) {
                    bare.push(format!("{pack} {} {:?} {:?}", n.id, r.show, r.label));
                }
                if view == rekindle_types::dto::skin_tree_role::ViewKey::Communities {
                    communities += 1;
                    assert_eq!(r.label.as_deref(), Some("Communities"), "{pack}");
                }
            }
        }
    }
    assert!(communities >= 8, "{communities} Communities tabs in flow");
    assert_eq!(bare, Vec::<String>::new());
}
