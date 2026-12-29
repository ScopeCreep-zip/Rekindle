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
