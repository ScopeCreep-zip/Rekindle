use std::collections::BTreeMap;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use rekindle_types::config::user::{KeyRules, KeymapPreset};
use tokio::time::Instant;

use super::entries;
use crate::input::action::Snapshot;
use crate::input::key::Key;
use crate::input::keymap::{Keymap, Table};
use crate::input::mode::{Focus, Mode};
use crate::overlay::Over;
use crate::tokens::{Chrome, Theme};

/// What the menu lists, reached by the key a user opens it with.
fn listed(keymap: &Keymap) -> Vec<(String, String)> {
    let mut focus: Focus<Over> = Focus::new(Mode::Normal);
    let state = Snapshot::default();
    let space = Key::parse("ctrl-w").expect("a key");
    focus.press(space, keymap, &state, Instant::now());
    entries(focus.chord().expect("the menu"), keymap, &state)
        .into_iter()
        .map(|entry| (entry.keys, entry.label))
        .collect()
}

#[test]
fn a_family_shares_a_row_until_one_of_its_keys_is_unbound() {
    let (mut keymap, errors) = Keymap::load(KeymapPreset::Default, &BTreeMap::new());
    assert_eq!(errors, []);
    let together = ("h j k l".to_owned(), "focus".to_owned());
    assert!(listed(&keymap).contains(&together));
    let none = KeyRules::Always("none".to_owned());
    keymap
        .bind(Table::Window, "k", &none, true)
        .expect("a key can be unbound");
    keymap
        .bind(Table::Window, "up", &none, true)
        .expect("a key can be unbound");
    keymap
        .bind(Table::Window, "ctrl-k", &none, true)
        .expect("a key can be unbound");
    let listed = listed(&keymap);
    assert!(!listed.contains(&together));
    assert!(listed.contains(&("h".to_owned(), "focus left".to_owned())));
}

fn menu(width: u16, height: u16, page: usize) -> (Buffer, super::Pages) {
    let (keymap, errors) = Keymap::load(KeymapPreset::Default, &BTreeMap::new());
    assert!(errors.is_empty(), "{errors:?}");
    let state = Snapshot::default();
    let mut focus: Focus<Over> = Focus::new(Mode::Normal);
    focus.press(
        Key::parse("space").expect("space"),
        &keymap,
        &state,
        Instant::now(),
    );
    let screen = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(screen);
    let pages = super::draw(
        focus.chord().expect("Space opens the menu"),
        page,
        &keymap,
        &state,
        &Theme::narrowest().expect("theme"),
        screen,
        &mut buffer,
    );
    (buffer, pages)
}

fn row(buffer: &Buffer, y: u16) -> String {
    (buffer.area.left()..buffer.area.right())
        .map(|x| buffer[(x, y)].symbol())
        .collect()
}

#[test]
fn menu_sections_never_leave_a_heading_without_an_action() {
    for width in [40, 84, 120, 315] {
        let (_, pages) = menu(width, 70, 0);
        for page in 0..pages.of {
            let (buffer, pages) = menu(width, 70, page);
            for y in pages.area.top() + 1..pages.area.bottom() - 1 {
                let line = row(&buffer, y);
                for group in crate::input::action::Group::ALL {
                    if line.contains(&group.label().to_uppercase()) {
                        let heading = pages
                            .node
                            .children
                            .iter()
                            .find(|node| {
                                node.role == crate::a11y::Role::Heading
                                    && node.name == group.label()
                                    && node.bounds.y == y
                            })
                            .expect("painted heading has a semantic owner");
                        assert!(
                            pages
                                .node
                                .children
                                .iter()
                                .any(|node| node.role == crate::a11y::Role::Item
                                    && node.bounds.x == heading.bounds.x
                                    && node.bounds.y == y + 1),
                            "{width} columns, page {page}: orphaned {} at row {y}",
                            group.label(),
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn menu_keeps_dismissal_guidance_visible_on_every_page() {
    for width in [40, 84, 120, 315] {
        let (_, pages) = menu(width, 24, 0);
        for page in 0..pages.of {
            let (buffer, pages) = menu(width, 24, page);
            assert!(row(&buffer, pages.area.bottom() - 1).contains("Esc"));
        }
    }
}

#[test]
fn popup_uses_the_selected_chrome_without_changing_its_content_area() {
    let area = Rect::new(2, 2, 40, 8);
    let mut quiet = Buffer::empty(Rect::new(0, 0, 50, 12));
    let mut pipes = quiet.clone();
    let theme = Theme::narrowest().expect("theme");
    let quiet_inner = super::super::framed(
        "Choose",
        "",
        &theme.clone().with_chrome(Chrome::Quiet),
        area,
        &mut quiet,
    );
    let pipes_inner = super::super::framed(
        "Choose",
        "",
        &theme.with_chrome(Chrome::Pipes),
        area,
        &mut pipes,
    );
    assert_eq!(quiet_inner, pipes_inner);
    assert_eq!(quiet[(area.x, area.y + 1)].symbol(), " ");
    assert_eq!(pipes[(area.x, area.y + 1)].symbol(), "|");
    assert_eq!(pipes[(area.x, area.y)].symbol(), "+");
    assert_eq!(pipes[(area.right() - 1, area.bottom() - 1)].symbol(), "+");
}

#[test]
fn section_packing_preserves_every_action_and_repeats_its_heading() {
    let (keymap, errors) = Keymap::load(KeymapPreset::Default, &BTreeMap::new());
    assert!(errors.is_empty(), "{errors:?}");
    let state = Snapshot::default();
    let mut focus: Focus<Over> = Focus::new(Mode::Normal);
    focus.press(
        Key::parse("space").expect("space"),
        &keymap,
        &state,
        Instant::now(),
    );
    let entries = entries(focus.chord().expect("menu"), &keymap, &state);
    for height in 2..36 {
        let mut seen = Vec::new();
        for column in super::layout::columns(&entries, height) {
            assert!(column.len() <= height);
            let mut group = None;
            for (at, row) in column.iter().enumerate() {
                match row {
                    super::layout::Row::Heading(named) => {
                        group = Some(*named);
                        assert!(matches!(
                            column.get(at + 1),
                            Some(super::layout::Row::Action(_))
                        ));
                    }
                    super::layout::Row::Action(entry) => {
                        assert_eq!(group, Some(entry.group));
                        seen.push(*entry);
                    }
                    super::layout::Row::Gap => {}
                }
            }
        }
        assert_eq!(seen, entries.iter().collect::<Vec<_>>(), "height {height}");
    }
}

#[test]
fn menus_remain_bounded_when_the_terminal_shrinks() {
    for width in 0..10 {
        for height in 0..10 {
            let (buffer, pages) = menu(width, height, usize::MAX);
            assert!(pages.area.right() <= buffer.area.right());
            assert!(pages.area.bottom() <= buffer.area.bottom());
        }
    }
}
