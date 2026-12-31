use super::{Item, List, Move, Row};

fn rows(names: &[&str]) -> Vec<Row> {
    let mut rows = vec![Row::note("A heading")];
    rows.extend(
        names
            .iter()
            .map(|name| Row::new(Item::Fold((*name).to_owned()), *name)),
    );
    rows
}

fn chosen(list: &List, rows: &[Row]) -> String {
    match list.selected(rows) {
        Some(Item::Fold(name)) => name.clone(),
        other => panic!("{other:?} is chosen"),
    }
}

#[test]
fn the_choice_stays_on_what_it_is_while_rows_come_and_go() {
    let before = rows(&["b", "c"]);
    let mut list = List::default();
    assert_eq!(chosen(&list, &before), "b", "a heading is never chosen");
    list.go(Move::Next, &before);
    assert_eq!(chosen(&list, &rows(&["a", "b", "c", "d"])), "c");
    assert_eq!(chosen(&list, &rows(&["a", "b"])), "a", "it is gone");
}

#[test]
fn the_choice_is_always_on_screen() {
    let rows = rows(&["a", "b", "c", "d", "e"]);
    let mut list = List::default();
    for _ in 0..4 {
        list.go(Move::Next, &rows);
        let at = list.at(&rows);
        list.first = list.first_row(&rows, at, 3);
        assert!((list.first..list.first + 3).contains(&at.expect("a row")));
    }
    list.go(Move::First, &rows);
    assert_eq!(
        list.first_row(&rows, list.at(&rows), 3),
        0,
        "with its heading"
    );
}

#[test]
fn a_page_can_read_past_its_last_action_without_reactivating_it() {
    let mut rows = vec![Row::new(Item::Fold("copy".to_owned()), "Copy")];
    rows.extend((0..20).map(|index| Row::note(format!("Diagnostic {index}"))));
    let mut list = List::default();
    list.browse(Move::Last, &rows);
    assert_eq!(list.at(&rows), Some(20));
    assert_eq!(
        list.selected(&rows),
        None,
        "a read-only fact cannot activate Copy"
    );
    list.first = list.first_row(&rows, list.at(&rows), 4);
    assert_eq!(list.first, 17);
    list.browse(Move::First, &rows);
    assert_eq!(list.selected(&rows), rows[0].item.as_ref());
}

#[test]
fn pointer_focus_on_a_fact_does_not_leave_an_action_armed() {
    use ratatui::{buffer::Buffer, layout::Rect};

    let rows = vec![
        Row::new(Item::Fold("copy".to_owned()), "Copy"),
        Row {
            text: "Known peers".to_owned(),
            right: "0".to_owned(),
            detail: Some("No peers reported".to_owned()),
            ..Row::default()
        },
    ];
    let area = Rect::new(3, 4, 40, 6);
    let mut list = List::default();
    list.draw(
        &rows,
        true,
        &crate::tokens::Theme::narrowest().expect("theme"),
        area,
        &mut Buffer::empty(area),
    );
    assert_eq!(list.click(5), None);
    assert_eq!(list.selected(&rows), None);
    assert_eq!(list.selected_row(&rows).expect("fact").text, "Known peers");
    let nodes = list.nodes(&rows, true);
    assert!(nodes[1].focused);
    assert_eq!(nodes[1].value.as_deref(), Some("0 — No peers reported"));
    assert!(nodes[1].actions.is_empty(), "a fact does nothing");
}

#[test]
fn inactive_panels_remember_selection_without_painting_another_cursor() {
    use crate::tokens::{Glyph, Theme};
    use ratatui::{buffer::Buffer, layout::Rect};

    let rows = rows(&["first", "second"]);
    let mut list = List::default();
    list.go(Move::Next, &rows);
    let area = Rect::new(0, 0, 30, 6);
    let theme = Theme::narrowest().expect("theme");
    for focused in [true, false, true] {
        let mut buffer = Buffer::empty(area);
        list.draw(&rows, focused, &theme, area, &mut buffer);
        let cursors = buffer
            .content()
            .iter()
            .filter(|cell| cell.symbol() == theme.glyph(Glyph::Bar))
            .count();
        assert_eq!(cursors, usize::from(focused));
        assert_eq!(chosen(&list, &rows), "second");
    }
}
