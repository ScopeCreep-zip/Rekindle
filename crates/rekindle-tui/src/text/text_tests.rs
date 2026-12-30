use proptest::prelude::*;

use super::{cut, width, wrap, Cells, Keep, Safe, Wrap};

fn rows(text: &str, cells: u16, mode: Wrap) -> Vec<&str> {
    wrap(text, Cells(cells), mode)
        .into_iter()
        .map(|row| text.get(row).expect("a row is whole characters"))
        .collect()
}

#[test]
fn hostile_text_is_only_shown() {
    let text = "a\x1b[2Jb\x07\u{202E}c\x1b]0;owned\x07\td";
    assert_eq!(Safe::block(text).as_str(), "abc    d");
    assert_eq!(Safe::line("two\n\nlines").as_str(), "two lines");
    assert_eq!(Safe::block("a\r\nb").as_str(), Safe::block("a\nb").as_str());
}

#[test]
fn a_character_keeps_a_bounded_number_of_marks() {
    let stacked = format!("e{}", "\u{0301}".repeat(5_000));
    let safe = Safe::block(&stacked);
    assert_eq!(
        safe.as_str().chars().count(),
        9,
        "one letter and eight marks"
    );
    assert_eq!(width(safe.as_str()), Cells(1));
}

#[test]
fn what_others_wrote_is_not_printed_by_debug() {
    assert_eq!(format!("{:?}", Safe::line("a name")), "Safe(..)");
}

#[test]
fn prose_breaks_between_words_and_the_space_is_on_neither_row() {
    assert_eq!(rows("the quick fox", 9, Wrap::Prose), ["the quick", "fox"]);
    assert_eq!(rows("the quick fox", 10, Wrap::Prose), ["the quick", "fox"]);
    assert_eq!(rows("a\n\nb", 9, Wrap::Prose), ["a", "", "b"]);
    assert_eq!(rows("unbreakable", 5, Wrap::Prose), ["unbre", "akabl", "e"]);
}

#[test]
fn code_keeps_spaces() {
    assert_eq!(rows("a  b    c", 4, Wrap::Code), ["a  b", "    ", "c"]);
    assert_eq!(rows("    x", 3, Wrap::Code), ["   ", " x"]);
}

#[test]
fn a_character_wider_than_the_row_is_alone_on_it() {
    assert_eq!(rows("a界b", 1, Wrap::Prose), ["a", "界", "b"]);
    assert_eq!(rows("界界", 1, Wrap::Code), ["界", "界"]);
}

#[test]
fn a_cut_is_marked_and_keeps_the_end_asked_for() {
    assert_eq!(cut("transport", Cells(9), Keep::Start, "…"), "transport");
    assert_eq!(cut("transport", Cells(6), Keep::Start, "…"), "trans…");
    assert_eq!(cut("transport", Cells(6), Keep::End, "…"), "…sport");
    assert_eq!(cut("日本語", Cells(4), Keep::Start, "…"), "日…");
    assert_eq!(cut("transport", Cells(1), Keep::Start, "…"), "…");
    assert_eq!(cut("transport", Cells(0), Keep::Start, "…"), "");
    assert_eq!(cut("transport", Cells(2), Keep::Start, "..."), "");
}

/// Text in five scripts with characters that join, stack and take two cells.
fn any_text() -> impl Strategy<Value = String> {
    let part = prop_oneof![
        4 => "[a-z ]{1,8}",
        1 => "[日本語中文]{1,3}",
        1 => "[가-힣]{1,3}",
        1 => "[а-я]{1,4}",
        1 => "[א-ת]{1,4}",
        1 => Just("e\u{0301}".to_owned()),
        1 => Just("👩‍👩‍👧".to_owned()),
        1 => Just("🇸🇪".to_owned()),
        1 => Just("\n".to_owned()),
    ];
    proptest::collection::vec(part, 0..12).prop_map(|parts| parts.concat())
}

/// What a stranger may send: any characters at all, with the ones that act
/// on a terminal or hide text made likely.
fn any_hostile() -> impl Strategy<Value = String> {
    let part = prop_oneof![
        4 => any::<String>(),
        1 => Just("\x1b[2J".to_owned()),
        1 => Just("\x1b]52;c;aGk=\x07".to_owned()),
        1 => Just("\x1b]8;;https://example.org\x1b\\".to_owned()),
        1 => Just("\u{9b}31m".to_owned()),
        1 => Just("\u{202e}".to_owned()),
        1 => Just("\u{200b}".to_owned()),
        1 => Just("\r".to_owned()),
        1 => Just("\t".to_owned()),
        1 => Just("\u{0301}".repeat(40)),
    ];
    proptest::collection::vec(part, 0..8).prop_map(|parts| parts.concat())
}

proptest! {
    #[test]
    fn nothing_a_stranger_sends_acts_on_the_terminal(text in any_hostile()) {
        let block = Safe::block(&text);
        for character in block.as_str().chars() {
            prop_assert!(
                character == '\n' || !character.is_control(),
                "{character:?} would act on a terminal"
            );
            prop_assert!(
                !rekindle_types::format_chars::is_hidden_format(character),
                "{character:?} hides or reorders text"
            );
        }
        // Made safe twice is made safe once.
        let again = Safe::block(block.as_str());
        prop_assert_eq!(again.as_str(), block.as_str());
        let line = Safe::line(&text);
        prop_assert!(!line.as_str().contains('\n'), "a name is one line");
        prop_assert!(!line.as_str().starts_with(' ') && !line.as_str().ends_with(' '));
        // No character carries more marks than a cell can show.
        for cluster in unicode_segmentation::UnicodeSegmentation::graphemes(block.as_str(), true) {
            let marks = cluster
                .chars()
                .filter(|c| unicode_width::UnicodeWidthChar::width(*c) == Some(0))
                .count();
            prop_assert!(marks <= 8, "{marks} marks on one character");
        }
    }

    #[test]
    fn cut_never_overflows(text in any_text(), cells in 0u16..40, end in any::<bool>()) {
        let line = Safe::line(&text);
        let keep = if end { Keep::End } else { Keep::Start };
        let shown = cut(line.as_str(), Cells(cells), keep, "…");
        prop_assert!(width(&shown) <= Cells(cells), "{shown:?} in {cells}");
        if width(line.as_str()) > Cells(cells) && cells > 0 {
            prop_assert!(shown.contains('…'), "a cut text says so: {shown:?}");
        }
    }

    #[test]
    fn wrap_always_advances(text in any_text(), cells in 1u16..40, code in any::<bool>()) {
        let block = Safe::block(&text);
        let text = block.as_str();
        let mode = if code { Wrap::Code } else { Wrap::Prose };
        let rows = wrap(text, Cells(cells), mode);
        let mut end = 0;
        for row in &rows {
            prop_assert!(row.start >= end, "rows are in order and apart");
            let shown = text.get(row.clone());
            prop_assert!(shown.is_some(), "a row is whole characters");
            let shown = shown.unwrap_or_default();
            // A row wider than asked holds one character and nothing else.
            if width(shown) > Cells(cells) {
                prop_assert_eq!(
                    unicode_segmentation::UnicodeSegmentation::graphemes(shown, true).count(),
                    1
                );
            }
            end = row.end;
        }
        prop_assert_eq!(rows.len() >= text.split('\n').count(), true);
        if code {
            // Code loses nothing but its line ends.
            let kept: String = rows.iter().filter_map(|row| text.get(row.clone())).collect();
            prop_assert_eq!(kept, text.replace('\n', ""));
        }
    }
}
