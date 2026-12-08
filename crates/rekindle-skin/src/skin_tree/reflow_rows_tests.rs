//! The reflowed flow's rows (ADR 0024), checked over every built-in.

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
    super::flow_of(shell.window, shell.reflow.as_ref().unwrap(), &shell.root)
}

/// Linux crit49 (item 3): Symbiosis's reflowed group chat at 407 x 301
/// scrolled its body 22 px (307 in 285), and at the chat floor the bottom
/// row was cut, while a constant budget test passed. Every built-in's
/// shell serves its budget at its floor width; where the floor is below
/// the pack's authored minimum, the reflowed flow, measured from its
/// served rows, fits the floor with no outer scroll, no control cut and
/// the tabs on one row, and stays usable at every width from the floor's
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

/// The lead (PR 54 item 2): XGlow's buddy list lays authored at 287 x 379,
/// and a per-kind floor of 287 x 472 kept it from being sized down to it.
/// Each built-in window's floor, pinned: the packs whose reflow is usable
/// below their authored minimum come down to that size (Symbiosis's buddy
/// list to 240 x 382), and the others stop at their authored minimum
/// (XGlow's buddy list at 287 x 379; Symbiosis's chat at its 407 x 357:
/// narrower, its reflowed body would not hold the conversation's 380 px
/// content minimum). The head sections and actions lie within the pack's
/// kept frame stacks (`Flow::stacked`, Linux #83), so Total Chaos's buddy
/// list stops at its 470 x 380: its 181 px head stack, 168 px of content
/// and 94 px of actions (its 61 px foot stack holds 49 px of them) need
/// 455 px at 470 px wide; and Alloy's at its 376 x 430 (431 px needed).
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
    "symbiosis Main 240x382 of 368x555",
    "symbiosis Chat 407x357 of 407x357",
    "symbiosis Community 777x701 of 777x701",
    "xfire-classic Main 268x412 of 371x430",
    "xfire-classic Chat 412x323 of 435x341",
    "xfire-classic Community 782x667 of 805x771",
    "combat Main 240x442 of 340x490",
    "combat Chat 605x328 of 605x328",
    "combat Community 782x673 of 975x758",
    "onyx Main 388x320 of 388x320",
    "onyx Chat 396x298 of 396x298",
    "onyx Community 766x642 of 766x642",
    "spacecowboy Main 240x530 of 345x555",
    "spacecowboy Chat 412x329 of 438x370",
    "spacecowboy Community 782x673 of 808x714",
    "stealthx Main 240x258 of 400x400",
    "stealthx Chat 543x300 of 543x300",
    "stealthx Community 913x608 of 913x608",
    "total-chaos Main 470x380 of 470x380",
    "total-chaos Chat 412x340 of 480x380",
    "total-chaos Community 782x684 of 850x860",
    "xslimfire Main 243x470 of 342x492",
    "xslimfire Chat 412x318 of 416x330",
    "xslimfire Community 786x659 of 786x659",
    "alloy Main 376x430 of 376x430",
    "alloy Chat 418x314 of 418x314",
    "alloy Community 788x658 of 788x658",
    "simple-x Main 374x270 of 374x270",
    "simple-x Chat 419x304 of 419x304",
    "simple-x Community 789x648 of 789x648",
    "xglow Main 287x379 of 287x379",
    "xglow Chat 407x348 of 407x348",
    "xglow Community 777x675 of 777x675",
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
    assert!(
        budget.sections.contains(&(ReflowSection::Title, 62)),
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
