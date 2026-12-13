//! The reflowed flow's rows (ADR 0024), checked over every built-in.

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_tree_role::ViewKey;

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
    super::flow_of(shell.window, shell.reflow.as_ref().unwrap(), &shell.root)
}

/// Linux crit49 (item 3): Symbiosis's reflowed group chat at 407 x 301
/// scrolled its body 22 px (307 in 285), and at the chat floor the bottom
/// row was cut, while a constant budget test passed. Every built-in's
/// shell serves its budget at its floor width; where the floor is below
/// the pack's authored minimum, the reflowed flow, measured from its
/// served rows, fits the floor with no outer scroll, no control cut and
/// no tab cut, and stays usable at every width from the floor's
/// up to the authored minimum's at the floor's height.
#[test]
fn every_builtin_flow_is_usable_at_its_floor_below_its_authored_minimum() {
    let mut short = Vec::new();
    for (pack, shell) in shells() {
        let reflow = shell.reflow.as_ref().unwrap();
        assert_eq!(
            reflow.budget,
            Some(super::served(
                &flow_at(&shell),
                shell.window,
                shell.floor_width
            ))
        );
        let (fw, fh) = (shell.floor_width, shell.floor_height);
        if (fw, fh) == (shell.min_width, shell.min_height) {
            continue;
        }
        let flow = flow_at(&shell);
        for w in fw..=shell.min_width {
            if super::usable_height(&flow, shell.window, w).is_none_or(|need| need > fh) {
                short.push(format!("{pack} {:?} at {w}x{fh}", shell.window));
            }
        }
    }
    assert_eq!(short, Vec::<String>::new());
}

/// At the old 407 px width Symbiosis's compact layout reserves the full
/// roster, action rows, separate lobby and transcript in its chat section.
#[test]
fn the_budget_includes_symbiosis_reflowed_group_header() {
    let (_, shell) = shells()
        .into_iter()
        .find(|(p, s)| *p == "symbiosis" && s.window == SkinWindow::Chat)
        .unwrap();
    let flow = flow_at(&shell);
    use rekindle_types::dto::skin_reflow::ReflowSection;
    assert!(flow
        .budget(407)
        .sections
        .contains(&(ReflowSection::Content, 192)));
}

/// At wide reflowed sizes all header actions fit on one line. The lobby
/// still needs a line of its own between that header and the transcript.
#[test]
fn every_compact_chat_budgets_a_separate_lobby_row_at_wide_sizes() {
    use rekindle_types::dto::skin_reflow::ReflowSection;
    let short: Vec<_> = shells()
        .into_iter()
        .filter(|(_, shell)| shell.window == SkinWindow::Chat)
        .filter_map(|(pack, shell)| {
            let budget = flow_at(&shell).budget(700);
            (!budget.sections.contains(&(ReflowSection::Content, 150)))
                .then_some((pack, budget.sections))
        })
        .collect();
    assert!(short.is_empty(), "{short:?}");
}

/// The lead (PR 54 item 2): the floor exists only for reflow below a
/// pack's authored minimum, and never below the Host's content minimum.
/// Every built-in window's floor is at most its authored minimum, and at
/// least the content minimum on each axis (in the reflowed body, its
/// content section holds it: `usable_height`).
#[test]
fn every_floor_is_within_its_authored_minimum_and_above_the_content_minimum() {
    let mut wrong = Vec::new();
    for (pack, shell) in shells() {
        let (fw, fh) = (shell.floor_width, shell.floor_height);
        let (cw, ch) = shape::content_minimum(shell.window);
        if fw > shell.min_width || fh > shell.min_height || fw < cw || fh < ch {
            wrong.push(format!(
                "{pack} {:?}: floor {fw}x{fh}, authored {}x{}",
                shell.window, shell.min_width, shell.min_height
            ));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// Pin the served floors against their authored minima. Reflow keeps the
/// usual frame stacks where its semantic rows fit. Tighter windows share
/// bands and reduce space reserved for art and content to fit their controls.
#[test]
fn every_builtin_floor_is_pinned() {
    let floors: Vec<String> = shells()
        .iter()
        .map(|(pack, s)| {
            format!(
                "{pack} {:?} {}x{} of {}x{}",
                s.window, s.floor_width, s.floor_height, s.min_width, s.min_height
            )
        })
        .collect();
    assert_eq!(floors, PINNED);
}

/// Each built-in window's floor of its authored minimum, in pack order.
const PINNED: [&str; 33] = [
    "symbiosis Main 296x541 of 368x555",
    "symbiosis Chat 392x350 of 407x357",
    "symbiosis Community 762x617 of 777x701",
    "xfire-classic Main 316x412 of 371x430",
    "xfire-classic Chat 420x323 of 435x341",
    "xfire-classic Community 790x667 of 805x771",
    "combat Main 269x465 of 340x490",
    "combat Chat 392x320 of 605x328",
    "combat Community 790x673 of 975x758",
    "onyx Main 376x314 of 388x320",
    "onyx Chat 396x292 of 396x298",
    "onyx Community 762x608 of 766x642",
    "spacecowboy Main 273x530 of 345x555",
    "spacecowboy Chat 420x329 of 438x370",
    "spacecowboy Community 790x673 of 808x714",
    "stealthx Main 248x314 of 400x400",
    "stealthx Chat 392x290 of 543x300",
    "stealthx Community 762x606 of 913x608",
    "total-chaos Main 312x374 of 470x380",
    "total-chaos Chat 420x340 of 480x380",
    "total-chaos Community 790x684 of 850x860",
    "xslimfire Main 273x470 of 342x492",
    "xslimfire Chat 392x320 of 416x330",
    "xslimfire Community 762x608 of 786x659",
    "alloy Main 294x416 of 376x430",
    "alloy Chat 410x292 of 418x314",
    "alloy Community 762x608 of 788x658",
    "simple-x Main 374x270 of 374x270",
    "simple-x Chat 418x292 of 419x304",
    "simple-x Community 762x615 of 789x648",
    "xglow Main 287x379 of 287x379",
    "xglow Chat 392x290 of 407x348",
    "xglow Community 762x606 of 777x675",
];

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

#[test]
fn classic_compact_title_budget_counts_only_drawn_borders() {
    use rekindle_types::dto::skin_reflow::ReflowSection;
    let (_, shell) = shells()
        .into_iter()
        .find(|(p, s)| *p == "xfire-classic" && s.window == SkinWindow::Main)
        .unwrap();
    let flow = flow_at(&shell);
    let budget = flow.budget(268);
    // Three rows at 268: the drag strip around the logo and the name (48 +
    // 4 + 88, one row of 24), the status and its arrow (24), the menu bar
    // (26), with 4 px gaps and padding: 90. The window lays 90; the 62 once
    // pinned here counted the strip as an empty 64 px grip (2026-12-12).
    assert!(
        budget.sections.contains(&(ReflowSection::Title, 90)),
        "{budget:?}"
    );
    assert!(budget.sections.contains(&(ReflowSection::Content, 168)));
}

/// Linux #83: Classic's reflowed community window, at its 782 x 667
/// floor, laid 508 px of content against a served budget of 122 px: the
/// floor was decided from the body raised to the Host's content minimum
/// ([`super::usable_height`]) while the budget left that out. Every
/// built-in window whose floor is below its authored minimum serves a
/// budget that is exactly the body its floor holds.
#[test]
fn every_served_budget_is_the_body_its_floor_was_decided_from() {
    let mut drift = Vec::new();
    for (pack, shell) in shells() {
        if (shell.floor_width, shell.floor_height) == (shell.min_width, shell.min_height) {
            continue;
        }
        let flow = flow_at(&shell);
        let budget = shell.reflow.as_ref().unwrap().budget.clone().unwrap();
        let need = super::usable_height(&flow, shell.window, shell.floor_width);
        let held = i32::from(budget.height) + 2 * flow.inset();
        // The shortfall lands in the content row and nowhere else: the
        // row holds the content minimum with its padding, and the body's
        // overhead (its padding and the gaps between rows) is the flow's.
        use rekindle_types::dto::skin_reflow::ReflowSection;
        let (_, content_h) = crate::shape::content_minimum(shell.window);
        let row = |rows: &[(ReflowSection, i32)]| {
            rows.iter()
                .find(|r| r.0 == ReflowSection::Content)
                .map_or(0, |r| r.1)
        };
        let served_rows: Vec<(ReflowSection, i32)> = budget
            .sections
            .iter()
            .map(|r| (r.section, i32::from(r.height)))
            .collect();
        let raw = flow.budget(i32::from(shell.floor_width));
        let overhead =
            |h: i32, rows: &[(ReflowSection, i32)]| h - rows.iter().map(|r| r.1).sum::<i32>();
        if row(&served_rows) < i32::from(content_h) + 2 * super::size::SECTION_PAD
            || overhead(i32::from(budget.height), &served_rows)
                != overhead(raw.height, &raw.sections)
        {
            drift.push(format!(
                "{pack} {:?}: content row {} (minimum {} + padding), overhead {} vs the flow's {}",
                shell.window,
                row(&served_rows),
                content_h,
                overhead(i32::from(budget.height), &served_rows),
                overhead(raw.height, &raw.sections)
            ));
        }
        if need.map(i32::from) != Some(held) || need != Some(shell.floor_height) {
            drift.push(format!(
                "{pack} {:?}: floor {}x{}, usable {need:?}, budget body {} (+{} inset)",
                shell.window,
                shell.floor_width,
                shell.floor_height,
                budget.height,
                2 * flow.inset()
            ));
        }
    }
    assert_eq!(drift, Vec::<String>::new());
}

/// Every window's floor holds every page it can show: a floor below the
/// authored minimum fits each page, and a window kept at its authored
/// minimum has no smaller size that does, with the rows and controls
/// that are applicable there. A tab that scrolls into view and a control
/// on an inactive page are both part of the flow.
#[test]
fn every_builtin_window_reflows_at_a_floor_that_keeps_its_controls() {
    use rekindle_types::dto::skin_tree::{NodeRole, SlotKey};

    let mut faults = Vec::new();
    for (pack, shell) in shells() {
        let (w, h) = (shell.floor_width, shell.floor_height);
        let flow = flow_at(&shell);
        let name = format!("{pack} {:?}", shell.window);
        // Either the floor is below the authored minimum and every page
        // fits there, or no size below it fits every page (the Host's own
        // search, `pack_floor`) and the window keeps its authored minimum.
        let (mw, mh) = (shell.min_width, shell.min_height);
        if (w, h) == (mw, mh) {
            let widest = mw.saturating_sub(u16::from(!flow.tight));
            let smaller = (0..=widest).find(|&x| {
                super::usable_height(&flow, shell.window, x)
                    .is_some_and(|need| need <= mh && (x < mw || need < mh))
            });
            if let Some(x) = smaller {
                faults.push(format!("{name}: fits every page at {x} px, kept {w}x{h}"));
            }
        } else if super::usable_height(&flow, shell.window, w).is_none_or(|need| need > h) {
            faults.push(format!("{name}: rows overflow {w}x{h}"));
        }

        let mut rendered = std::collections::BTreeSet::new();
        let mut pending: Vec<_> = flow
            .sections
            .iter()
            .flat_map(|(_, ns)| ns.iter().copied())
            .collect();
        while let Some(n) = pending.pop() {
            if rendered.insert(n.id.as_str()) {
                pending.extend(n.children.iter().filter(|c| {
                    flow.served
                        .get(c.id.as_str())
                        .is_some_and(|r| r.show != super::ReflowShow::None)
                }));
            }
        }
        let mut authored: Vec<_> = shell.root.iter().collect();
        while let Some(n) = authored.pop() {
            authored.extend(&n.children);
            // The direct-chat toolbar is an authored duplicate of the
            // app's status row, which mounts in the transcript in reflow.
            if n.role == NodeRole::Slot(SlotKey::DirectChatToolbar) || super::resizes(n) {
                continue;
            }
            if (n.role.interactive(&n.triggers) || matches!(n.role, NodeRole::Slot(_)))
                && !rendered.contains(n.id.as_str())
            {
                faults.push(format!("{name}: {} is missing", n.id));
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// At the served floor, the tab strip has room for all of its items, including
/// any wrapped rows. The old budget at 240 px served Symbiosis one 34 px row.
#[test]
fn every_builtin_reflow_floor_fits_its_full_tab_strip() {
    use rekindle_types::dto::skin_reflow::ReflowSection;

    let mut faults = Vec::new();
    for (pack, shell) in shells() {
        let flow = flow_at(&shell);
        let width = i32::from(shell.floor_width);
        let avail = flow.body_width(width) - 2 * super::size::SECTION_PAD;
        let tabs = flow.items(ReflowSection::Tabs, avail, ViewKey::Friends);
        let laid =
            (!tabs.is_empty()).then(|| super::rows(&tabs, avail).0 + 2 * super::size::SECTION_PAD);
        let budget = shell.reflow.as_ref().unwrap().budget.as_ref().unwrap();
        let served = budget
            .sections
            .iter()
            .find(|row| row.section == ReflowSection::Tabs)
            .map(|row| i32::from(row.height));
        if laid != served || tabs.iter().any(|tab| tab.w > avail) {
            faults.push(format!(
                "{pack} {:?} at {width}: tabs lay {laid:?} px in {avail} px of width, served {served:?}",
                shell.window
            ));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// Whether `id` is `n` or drawn inside it.
fn holds(n: &rekindle_types::dto::skin_tree::ShellNode, id: &str) -> bool {
    n.id == id || n.children.iter().any(|c| holds(c, id))
}

/// Every node the window lays in a section is in the Host's flow for that
/// section, the Host's own clones (`place.rs`'s Communities tab) with the
/// pack's: a tab the budget left out would wrap its row unbudgeted.
#[test]
fn every_served_tab_is_in_its_sections_flow() {
    use rekindle_types::dto::skin_reflow::ReflowShow;
    use rekindle_types::dto::skin_tree::NodeRole;
    let mut missing = Vec::new();
    let mut clones = 0;
    for (pack, shell) in shells() {
        let flow = flow_at(&shell);
        let mut stack: Vec<&rekindle_types::dto::skin_tree::ShellNode> =
            shell.root.iter().collect();
        while let Some(n) = stack.pop() {
            stack.extend(n.children.iter());
            if !matches!(n.role, NodeRole::Tab(_)) {
                continue;
            }
            let Some(&r) = flow.served.get(n.id.as_str()) else {
                continue;
            };
            if r.show == ReflowShow::None {
                continue;
            }
            let members = flow
                .sections
                .iter()
                .find(|(s, _)| *s == r.section)
                .map_or_default(|(_, ns)| ns.as_slice());
            if members.iter().any(|m| holds(m, &n.id)) {
                clones += usize::from(n.id.ends_with(".Communities"));
            } else {
                missing.push(format!(
                    "{pack} {:?} {} in {:?}",
                    shell.window, n.id, r.section
                ));
            }
        }
    }
    assert_eq!(missing, Vec::<String>::new());
    assert!(clones >= 8, "{clones} Host Communities tabs in a flow");
}

/// Classic's and Onyx's buddy-list `MainTitleBar` drag strips hold the
/// logo and the name; the window lays them inside the strip at their line
/// width and the Host budgeted a 64 x 24 grip, 28 px short (Mac reflow-fit
/// 2026-12-12). Every drag strip holding drawn children is budgeted around
/// them: as wide as their line or the row, as tall as their rows there.
#[test]
fn a_drag_strip_holding_children_is_budgeted_around_them() {
    use rekindle_types::dto::skin_tree::NodeRole;
    let mut short = Vec::new();
    let mut strips = 0;
    for (pack, shell) in shells() {
        let flow = flow_at(&shell);
        let width = i32::from(shell.floor_width);
        let avail = flow.body_width(width) - 2 * super::size::SECTION_PAD;
        for (_, members) in &flow.sections {
            for n in members.iter().filter(|n| n.role == NodeRole::Drag) {
                let kids = flow.kids(n, avail, ViewKey::Friends);
                if kids.is_empty() {
                    continue;
                }
                strips += 1;
                let w = super::line_width(&kids).min(avail);
                let need = (w, super::rows(&kids, w).0);
                let item = flow.item(n, avail, ViewKey::Friends).unwrap();
                if item.w < need.0 || item.h < need.1 {
                    short.push(format!(
                        "{pack} {} {:?} for {need:?}",
                        n.id,
                        (item.w, item.h)
                    ));
                }
            }
        }
    }
    assert!(strips >= 2, "{strips} drag strips holding children");
    assert_eq!(short, Vec::<String>::new());
}

/// The bar's width is the one in `scrollbar.css`, the rule the Host
/// budgets every reflowed row against ([`super::size::SCROLLBAR`]).
#[test]
fn the_budgeted_scrollbar_is_the_stylesheets() {
    let css = include_str!("../../../../src/styles/scrollbar.css");
    let rule = format!(
        "::-webkit-scrollbar {{\n    width: {}px;\n  }}",
        super::size::SCROLLBAR
    );
    assert!(
        css.contains(&rule),
        "scrollbar.css's ::-webkit-scrollbar width must equal size::SCROLLBAR"
    );
}

/// Total Chaos's buddy list at its 304 floor fit only with no scrollbar:
/// its title row was exactly full, one overflow showed the body's bar, the
/// row wrapped, and the wrap kept the overflow (Mac reflow-fit 2026-12-12).
/// At every built-in's floor each page's rows hold with the bar shown, and
/// the bar gone (the body 8 px wider) they lay no taller: the floor's height
/// never depends on the bar being absent.
#[test]
fn every_floor_holds_with_its_bar_shown_or_gone() {
    let mut faults = Vec::new();
    for (pack, shell) in shells() {
        if (shell.floor_width, shell.floor_height) == (shell.min_width, shell.min_height) {
            continue;
        }
        let flow = flow_at(&shell);
        let width = i32::from(shell.floor_width);
        let shown = flow.budget(width);
        let gone = flow.budget(width + super::size::SCROLLBAR);
        if !shown.cut.is_empty() || gone.height > shown.height {
            faults.push(format!(
                "{pack} {:?} at {width}: cut {:?}, {} px with the bar, {} without",
                shell.window, shown.cut, shown.height, gone.height
            ));
        }
    }
    assert_eq!(faults, Vec::<String>::new());
}
