use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use rekindle_types::config::user::{KeyTables, KeymapPreset};

use super::{Sheet, Target};
use crate::a11y::{text_form, Ids, Node};
use crate::input::action::{Action, Snapshot};
use crate::input::keymap::Keymap;
use crate::tokens::{Chrome, Theme};

fn draw(sheet: &mut Sheet, screen: Rect, chrome: Chrome, now: Duration) -> Node {
    let state = Snapshot::default();
    let keymap = Keymap::load(KeymapPreset::Default, &KeyTables::new()).0;
    let theme = Theme::narrowest()
        .expect("built-in theme")
        .with_chrome(chrome);
    let area = sheet.layout(screen, &state, now);
    sheet.draw(&state, &keymap, &theme, area, &mut Buffer::empty(screen))
}

#[test]
fn exploration_expands_columns_and_back_preserves_selection() {
    let mut sheet = Sheet::new(true);
    let state = Snapshot::default();
    let screen = Rect::new(0, 0, 84, 24);
    let compact = draw(&mut sheet, screen, Chrome::Quiet, Duration::ZERO);
    assert_eq!(
        compact
            .children
            .iter()
            .filter(|node| node.role == crate::a11y::Role::Heading)
            .count(),
        6
    );
    assert!(compact
        .children
        .iter()
        .any(|node| node.name == "Search all actions"));
    sheet.navigate(Action::PageDown, &state);
    let selected = sheet.selected(&state).expect("selected action");
    assert!(matches!(selected, Target::Run(_)));
    let expanded = draw(&mut sheet, screen, Chrome::Quiet, Duration::ZERO);
    assert!(expanded.bounds.height > compact.bounds.height);
    assert_eq!(expanded.bounds.height, screen.height * 4 / 5);
    assert_eq!(sheet.enter(selected), Some(selected));
    sheet.navigate(Action::Last, &state);
    let selected = sheet.selected(&state);
    assert!(sheet.back());
    assert_eq!(sheet.selected(&state), selected);
    sheet.navigate(Action::PageUp, &state);
    let returned = draw(&mut sheet, screen, Chrome::Quiet, Duration::ZERO);
    assert_eq!(returned.bounds, compact.bounds);
    assert!(!sheet.back(), "Escape at the compact root closes the sheet");
}

/// What a person sees: the keys end in one column, the sheet says how much
/// more there is, and only the chosen row has the bar.
#[test]
fn keys_stand_in_one_column_and_a_closed_sheet_says_there_is_more() {
    let state = Snapshot::default();
    let keymap = Keymap::load(KeymapPreset::Default, &KeyTables::new()).0;
    let theme = Theme::narrowest().expect("built-in theme");
    let screen = Rect::new(0, 0, 60, 24);
    let mut sheet = Sheet::new(true);
    let area = sheet.layout(screen, &state, Duration::ZERO);
    let mut buffer = Buffer::empty(screen);
    let node = sheet.draw(&state, &keymap, &theme, area, &mut buffer);
    let line = |y: u16| -> String {
        (0..screen.width)
            .map(|x| buffer[(x, y)].symbol().to_owned())
            .collect()
    };
    let drawn: Vec<String> = (area.top()..area.bottom()).map(line).collect();
    let shown = drawn.join("\n");
    assert!(
        shown.contains("1-2 / 6") || shown.contains("1–2 / 6"),
        "{shown}"
    );
    let ends: Vec<usize> = node
        .children
        .iter()
        .filter(|child| {
            child.role == crate::a11y::Role::Item && !child.bounds.is_empty() && child.bounds.x == 1
        })
        .filter_map(|child| {
            let Target::Run(action) = Sheet::named(&child.key)? else {
                return None;
            };
            let binding = keymap.chord_for(crate::input::keymap::Table::Menu, action, &state)?;
            let hint = crate::input::key::chord_label(&binding.keys);
            let row = (child.bounds.x..child.bounds.right())
                .map(|x| buffer[(x, child.bounds.y)].symbol().to_owned())
                .collect::<String>();
            assert!(
                row.trim_end().ends_with(&hint),
                "missing live hint {hint}: {row}"
            );
            Some(row)
        })
        .map(|row| row.trim_end_matches([' ', '|']).len())
        .collect();
    assert!(
        ends.len() >= 2,
        "alignment needs at least two visible shortcuts: {shown}"
    );
    assert!(ends.windows(2).all(|pair| pair[0] == pair[1]), "{shown}");
    let bars = node
        .children
        .iter()
        .filter(|child| !child.bounds.is_empty())
        .filter(|child| buffer[(child.bounds.x, child.bounds.y)].symbol() == ">")
        .count();
    assert_eq!(bars, 1, "{shown}");
}

#[test]
fn pointer_and_semantic_identity_resolve_the_same_visible_target() {
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        for width in [40, 84, 120] {
            let mut sheet = Sheet::new(true);
            let state = Snapshot::default();
            let node = draw(
                &mut sheet,
                Rect::new(0, 0, width, 24),
                chrome,
                Duration::ZERO,
            );
            for child in node
                .children
                .into_iter()
                .filter(|child| !child.bounds.is_empty())
            {
                let semantic = Sheet::named(&child.key).expect("named target");
                assert_eq!(sheet.hit((child.bounds.x, child.bounds.y)), Some(semantic));
                assert!(sheet.focus(semantic, &state));
                match semantic {
                    Target::Run(_) => assert_eq!(sheet.selected(&state), Some(semantic)),
                    Target::Group(task) => assert_eq!(
                        sheet.selected(&state),
                        task.actions().first().copied().map(Target::Run)
                    ),
                }
            }
        }
    }
}

#[test]
fn entrance_does_not_reannounce_the_logical_tree_and_reduced_motion_is_immediate() {
    let screen = Rect::new(0, 0, 84, 24);
    let mut moving = Sheet::new(false);
    let first = draw(&mut moving, screen, Chrome::Quiet, Duration::ZERO);
    let mut ids = Ids::default();
    let before = text_form(&ids.number(&first).expect("one focused node"));
    let settled = draw(&mut moving, screen, Chrome::Quiet, crate::motion::SLIDE);
    let after = text_form(&ids.number(&settled).expect("stable targets"));
    assert_eq!(before, after);
    assert!(first.bounds.height < settled.bounds.height);
    assert!(!moving.moving(crate::motion::SLIDE));
    let mut still = Sheet::new(true);
    assert_eq!(
        draw(&mut still, screen, Chrome::Quiet, Duration::ZERO).bounds,
        settled.bounds
    );
}

#[test]
fn resize_and_navigation_never_produce_out_of_bounds_targets() {
    for width in 0..12 {
        for height in 0..12 {
            for chrome in [Chrome::Quiet, Chrome::Pipes] {
                let mut sheet = Sheet::new(true);
                sheet.navigate(Action::Last, &Snapshot::default());
                let screen = Rect::new(0, 0, width, height);
                let node = draw(&mut sheet, screen, chrome, Duration::ZERO);
                assert!(node.bounds.right() <= screen.right());
                assert!(node.bounds.bottom() <= screen.bottom());
                for child in node.children.iter().filter(|node| !node.bounds.is_empty()) {
                    assert!(child.bounds.right() <= screen.right());
                    assert!(child.bounds.bottom() <= screen.bottom());
                }
            }
        }
    }
}

#[test]
fn moving_during_entrance_keeps_the_first_action_visible_when_settled() {
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let screen = Rect::new(0, 0, 84, 24);
        let state = Snapshot::default();
        let mut sheet = Sheet::new(false);
        draw(&mut sheet, screen, chrome, Duration::ZERO);
        let during = crate::motion::SLIDE / 4;
        let opening = draw(&mut sheet, screen, chrome, during);
        assert!(opening.bounds.height < 9);
        sheet.navigate(Action::Next, &state);
        draw(&mut sheet, screen, chrome, during);
        let settled = draw(&mut sheet, screen, chrome, crate::motion::SLIDE);
        assert_eq!(sheet.selected(&state), Some(Target::Run(Action::People)));
        for action in [Action::GoTo, Action::People] {
            let key = Target::Run(action).key();
            let row = settled
                .children
                .iter()
                .find(|node| node.key == key)
                .expect("action row");
            assert!(!row.bounds.is_empty(), "{action:?} hidden after entrance");
            assert_eq!(
                sheet.hit((row.bounds.x, row.bounds.y)),
                Some(Target::Run(action))
            );
        }
    }
}

#[test]
fn collapse_and_reexpand_fill_the_column_without_losing_selection() {
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let screen = Rect::new(0, 0, 84, 24);
        let state = Snapshot::default();
        let mut sheet = Sheet::new(true);
        assert!(sheet.focus(Target::Run(Action::Attach), &state));
        draw(&mut sheet, screen, chrome, Duration::ZERO);
        assert!(sheet.back());
        let compact = draw(&mut sheet, screen, chrome, Duration::ZERO);
        let selected = compact
            .children
            .iter()
            .find(|node| node.focused)
            .expect("selection");
        assert_eq!(selected.key, Target::Run(Action::Attach).key());
        assert!(!selected.bounds.is_empty());
        sheet.navigate(Action::PageDown, &state);
        let expanded = draw(&mut sheet, screen, chrome, Duration::ZERO);
        assert_eq!(sheet.selected(&state), Some(Target::Run(Action::Attach)));
        let mut previous_y = None;
        for action in super::catalog::Task::Conversation.actions() {
            let key = Target::Run(*action).key();
            let row = expanded
                .children
                .iter()
                .find(|node| node.key == key)
                .expect("conversation action");
            assert!(
                !row.bounds.is_empty(),
                "{action:?} hidden after reexpansion"
            );
            if let Some(y) = previous_y {
                assert_eq!(row.bounds.y, y + 1, "unused row between actions");
            }
            previous_y = Some(row.bounds.y);
        }
    }
}

#[test]
fn up_moves_the_cursor_without_dragging_the_visible_rows() {
    let state = Snapshot::default();
    let screen = Rect::new(0, 0, 84, 24);
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let mut sheet = Sheet::new(true);
        assert!(sheet.focus(Target::Run(Action::Detach), &state));
        let before = draw(&mut sheet, screen, chrome, Duration::ZERO);
        sheet.navigate(Action::Previous, &state);
        let after = draw(&mut sheet, screen, chrome, Duration::ZERO);
        assert_eq!(
            sheet.selected(&state),
            Some(Target::Run(Action::DeleteSession))
        );
        let visible = |node: &Node| {
            node.children
                .iter()
                .filter(|child| !child.bounds.is_empty())
                .map(|child| (child.key.clone(), child.bounds))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            visible(&before),
            visible(&after),
            "only selection should move within the viewport"
        );
    }
}

#[test]
fn horizontal_exploration_advances_one_column_and_retains_vertical_positions() {
    let state = Snapshot::default();
    let screen = Rect::new(0, 0, 84, 24);
    let mut sheet = Sheet::new(true);
    let first_heading = |node: &Node| {
        node.children
            .iter()
            .find(|child| child.role == crate::a11y::Role::Heading && !child.bounds.is_empty())
            .expect("visible category")
            .key
            .clone()
    };
    let initial = draw(&mut sheet, screen, Chrome::Quiet, Duration::ZERO);
    assert_eq!(first_heading(&initial), "sheet-people");
    sheet.navigate(Action::Next, &state);
    for _ in 0..3 {
        sheet.navigate(Action::CharacterRight, &state);
    }
    let moved = draw(&mut sheet, screen, Chrome::Quiet, Duration::ZERO);
    assert_eq!(
        first_heading(&moved),
        "sheet-conversation",
        "horizontal viewport moves one category"
    );
    for _ in 0..3 {
        sheet.navigate(Action::CharacterLeft, &state);
    }
    let returned = draw(&mut sheet, screen, Chrome::Quiet, Duration::ZERO);
    assert_eq!(first_heading(&returned), "sheet-people");
    assert_eq!(sheet.selected(&state), Some(Target::Run(Action::People)));
}

#[test]
fn entrance_at_the_reported_half_step_draws_inside_a_58_by_37_terminal() {
    let screen = Rect::new(0, 0, 58, 37);
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let mut sheet = Sheet::new(false);
        draw(&mut sheet, screen, chrome, Duration::ZERO);
        let half_step = draw(&mut sheet, screen, chrome, Duration::from_micros(24_720));
        assert_eq!(half_step.bounds.bottom(), screen.bottom());
        for millis in 25..=120 {
            let node = draw(&mut sheet, screen, chrome, Duration::from_millis(millis));
            assert_eq!(node.bounds.bottom(), screen.bottom());
            for child in node
                .children
                .iter()
                .filter(|child| !child.bounds.is_empty())
            {
                assert!(child.bounds.right() <= screen.right());
                assert!(child.bounds.bottom() <= screen.bottom());
            }
        }
    }
}
