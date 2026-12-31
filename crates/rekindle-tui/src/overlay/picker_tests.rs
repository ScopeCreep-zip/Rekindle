use std::sync::Arc;

use super::Picker;
use crate::input::action::Action;
use crate::pane::list::{Item, Row};

fn picker(names: &[&str]) -> Picker {
    let rows = names
        .iter()
        .enumerate()
        .map(|(at, name)| Row::new(Item::Entry(at), *name))
        .collect();
    Picker::new("Go to", rows, Arc::new(|| {}))
}

/// The matcher runs beside us, so what it found is waited for.
fn until_chosen(picker: &mut Picker, wanted: usize) {
    for _ in 0..500 {
        if picker.chosen() == Some(Item::Entry(wanted)) {
            return;
        }
    }
    panic!("entry {wanted} was never the one chosen");
}

#[test]
fn enter_on_nothing_typed_takes_the_first_row() {
    until_chosen(&mut picker(&["# transport", "# releases"]), 0);
}

#[test]
fn a_sign_narrows_by_kind_and_words_by_name() {
    let mut picker = picker(&["# relay", "@ relja", "~ release planning"]);
    picker.insert("@rel");
    until_chosen(&mut picker, 1);
    assert!(picker.apply(Action::DeleteToLineStart));
    picker.insert("~");
    until_chosen(&mut picker, 2);
}

#[test]
fn empty_results_remove_the_previous_pointer_target() {
    let mut picker = picker(&["Themes"]);
    let area = ratatui::layout::Rect::new(0, 0, 60, 12);
    let theme = crate::tokens::Theme::narrowest().expect("theme");
    picker.draw(&theme, area, &mut ratatui::buffer::Buffer::empty(area));
    let row = picker
        .node("picker".to_owned(), area, true)
        .children
        .into_iter()
        .find(|node| node.key == Item::Entry(0).key())
        .expect("choice");
    assert!(!row.bounds.is_empty());
    picker.listing.fill(Vec::new(), Vec::new());
    picker.draw(&theme, area, &mut ratatui::buffer::Buffer::empty(area));
    assert_eq!(picker.listing.click((row.bounds.x, row.bounds.y)), None);
}

#[test]
fn appearance_preview_keeps_context_and_only_the_selected_diagnostic_visible() {
    use crate::overlay::Over;
    use crate::tokens::{Chrome, Theme};
    use ratatui::{buffer::Buffer, layout::Rect};

    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let mut picker = picker(&["Saved theme", "Second theme", "Third theme"]);
        let rows = picker
            .listing
            .rows()
            .iter()
            .enumerate()
            .map(|(index, row)| Row {
                detail: Some(format!("Diagnostic for theme {index}")),
                ..row.clone()
            })
            .collect();
        picker.listing.fill(rows, Vec::new());
        picker.preview("Saved theme".to_owned());
        assert!(picker.listing.focus_named(&Item::Entry(1).key()));
        let mut over = Over::Picker(Box::new(picker));
        let theme = Theme::narrowest().expect("theme").with_chrome(chrome);
        for (width, height) in [(120, 40), (40, 24), (2, 2), (0, 0), (120, 40)] {
            let screen = Rect::new(3, 4, width, height);
            let area = over.area(screen);
            assert_eq!(area.intersection(screen), area);
            let mut buffer = Buffer::empty(screen);
            over.draw(&theme, area, &mut buffer);
            let node = over.node("preview".to_owned(), area, true).expect("dialog");
            assert!(node
                .value
                .as_deref()
                .expect("preview state")
                .contains("Saved: Saved theme. Preview: Second theme"));
            if width >= 40 && height >= 24 {
                let text: String = buffer
                    .content()
                    .iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect();
                assert!(text.contains("Saved: Saved theme"), "{text}");
                assert!(text.contains("Preview: Second theme"), "{text}");
                assert!(text.contains("Diagnostic for theme 1"), "{text}");
                assert!(!text.contains("Diagnostic for theme 0"), "{text}");
                assert!(!text.contains("Diagnostic for theme 2"), "{text}");
                assert!(text.contains("2/3"), "{text}");
                assert!(area.y > screen.y, "tab row stays exposed");
                if width == 120 {
                    assert!(area.width < width / 2, "preview workspace stays exposed");
                }
            }
            for child in &node.children {
                if !child.bounds.is_empty() {
                    assert_eq!(child.bounds.intersection(screen), child.bounds);
                }
            }
        }
    }
}
