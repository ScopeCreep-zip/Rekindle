use proptest::prelude::*;

use super::{paragraph, parts, said};

/// Each part of the whole of `source`: its text, and whether it is said.
fn told(source: &str) -> Vec<(&str, bool)> {
    parts(&(0..source.len()), &said(source))
        .into_iter()
        .map(|(range, look)| (source.get(range).expect("whole characters"), look.is_some()))
        .collect()
}

#[test]
fn markup_is_told_from_what_it_marks() {
    assert_eq!(
        told("a **bold** word"),
        [
            ("a ", true),
            ("**", false),
            ("bold", true),
            ("**", false),
            (" word", true)
        ]
    );
    assert_eq!(told("# Title"), [("# ", false), ("Title", true)]);
    assert_eq!(told("plain"), [("plain", true)]);
    assert_eq!(told(""), []);
}

#[test]
fn what_is_said_looks_as_it_will_when_read() {
    let source = "a **bold** `code` [text](https://example.org)";
    let found = said(source);
    let look_of = |word: &str| {
        let (_, look) = found
            .iter()
            .find(|(range, _)| source.get(range.clone()) == Some(word))
            .unwrap_or_else(|| panic!("{word:?} is said"));
        *look
    };
    assert!(look_of("bold").strong);
    assert!(look_of("code").code);
    assert!(look_of("text").link);
    assert!(!look_of("a ").strong);
}

#[test]
fn a_row_is_cut_where_it_ends_and_begins() {
    let source = "one **two** three";
    let found = said(source);
    // A row that begins inside what is said and ends inside markup.
    let row = 2..10;
    let cut: Vec<(&str, bool)> = parts(&row, &found)
        .into_iter()
        .map(|(range, look)| (source.get(range).expect("whole"), look.is_some()))
        .collect();
    assert_eq!(
        cut,
        [("e ", true), ("**", false), ("two", true), ("*", false)]
    );
    assert_eq!(parts(&(3..3), &found), []);
}

#[test]
fn a_paragraph_is_between_two_empty_lines() {
    let source = "first\nstill first\n\nsecond\n\nthird";
    assert_eq!(source.get(paragraph(source, 0)), Some("first\nstill first"));
    assert_eq!(source.get(paragraph(source, 8)), Some("first\nstill first"));
    assert_eq!(source.get(paragraph(source, 20)), Some("second"));
    assert_eq!(source.get(paragraph(source, source.len())), Some("third"));
    assert_eq!(source.get(paragraph(source, usize::MAX)), Some("third"));
    assert_eq!(paragraph("", 0), 0..0);
}

proptest! {
    #[test]
    fn the_parts_of_any_text_are_the_text(
        source in "[a-z *_`#>\\[\\]()\\n|é日-]{0,80}",
        from in 0usize..80,
        to in 0usize..80,
    ) {
        let found = said(&source);
        let whole = parts(&(0..source.len()), &found);
        let joined: String = whole
            .iter()
            .map(|(range, _)| source.get(range.clone()).expect("whole characters"))
            .collect();
        prop_assert_eq!(&joined, &source);
        // Any row, cut anywhere a character begins, is covered in order.
        let bound = |at: usize| (at.min(source.len())..=source.len())
            .find(|at| source.is_char_boundary(*at))
            .unwrap_or(source.len());
        let (start, end) = (bound(from.min(to)), bound(from.max(to)));
        let mut at = start;
        for (range, _) in parts(&(start..end), &found) {
            prop_assert_eq!(range.start, at);
            prop_assert!(range.end > range.start);
            at = range.end;
        }
        prop_assert_eq!(at, end);
        let inside = paragraph(&source, from);
        prop_assert!(source.get(inside).is_some());
    }
}
