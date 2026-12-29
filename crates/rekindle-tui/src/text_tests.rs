use super::{fit, width, wrap, Safe};

fn wrapped(text: &str, cells: usize) -> Vec<&str> {
    wrap(text, cells)
        .into_iter()
        .map(|line| text.get(line).expect("a whole character"))
        .collect()
}

#[test]
fn hostile_text_is_only_shown() {
    let text = "a\x1b[2Jb\x07\u{202E}c\x1b]0;owned\x07\td";
    assert_eq!(Safe::block(text).as_str(), "abc    d");
    assert_eq!(Safe::line("two\n\nlines").as_str(), "two lines");
}

#[test]
fn lines_break_between_words_and_never_inside_a_character() {
    assert_eq!(wrapped("the quick fox", 9), ["the quick", "fox"]);
    assert_eq!(wrapped("the quick fox", 10), ["the quick", "fox"]);
    assert_eq!(wrapped("a\n\nb", 9), ["a", "", "b"]);
    assert_eq!(wrapped("unbreakable", 5), ["unbre", "akabl", "e"]);
    for cells in 1..12 {
        let text = "日本語 and 👩‍👩‍👧 family";
        for line in wrapped(text, cells) {
            assert!(width(line) <= cells.max(2), "{line} in {cells}");
        }
    }
}

#[test]
fn a_cut_text_says_so_and_fits() {
    assert_eq!(fit("transport", 9), "transport");
    assert_eq!(fit("transport", 6), "trans…");
    assert_eq!(fit("日本語", 4), "日…");
}
