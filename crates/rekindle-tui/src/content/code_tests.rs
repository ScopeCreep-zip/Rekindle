use proptest::prelude::*;

use super::{load, ready, token, tones, Tone, LONGEST_LINE, MOST_LINES};

/// Each part of `line` as its text and tone.
fn parts<'a>(language: &str, line: &'a str) -> Vec<(&'a str, Tone)> {
    load();
    let all = tones(language, &[line]).expect("a known language");
    let line_parts = all.first().expect("one line");
    line_parts
        .iter()
        .map(|(range, tone)| (line.get(range.clone()).expect("whole characters"), *tone))
        .collect()
}

fn tone_of(language: &str, line: &str, word: &str) -> Tone {
    let found = parts(language, line)
        .into_iter()
        .find(|(text, _)| text.contains(word));
    found.unwrap_or_else(|| panic!("{word:?} is in {line:?}")).1
}

#[test]
fn a_line_of_rust_has_its_words_its_values_and_its_comment() {
    let line = "let count = 42; // how many";
    load();
    assert!(ready());
    assert_eq!(tone_of("rust", line, "let"), Tone::Keyword);
    assert_eq!(tone_of("rust", line, "42"), Tone::Literal);
    assert_eq!(tone_of("rust", line, "how many"), Tone::Comment);
    assert_eq!(tone_of("rust", line, "count"), Tone::Plain);
    assert_eq!(
        tone_of("rust", "let s = \"a // b\";", "a // b"),
        Tone::Literal
    );
}

#[test]
fn a_comment_carries_from_one_line_to_the_next() {
    load();
    let lines = ["/* begun", "still */ let x = 1;"];
    let all = tones("rust", &lines).expect("rust");
    assert_eq!(all[0], [(0..8, Tone::Comment)]);
    assert_eq!(all[1].first(), Some(&(0..8, Tone::Comment)));
    assert!(all[1].iter().any(|(_, tone)| *tone == Tone::Keyword));
}

#[test]
fn the_parts_cover_the_line_in_order_with_no_two_alike_side_by_side() {
    for (language, line) in [
        ("rust", "fn main() { println!(\"{}\", 1 + 2); }"),
        ("py", "def f(x):  return 'é' * x  # twice"),
        ("json", "{\"a\": [1, true, null]}"),
        ("sh", "echo \"$HOME\" | wc -l"),
        ("rust", ""),
    ] {
        let found = parts(language, line);
        let joined: String = found.iter().map(|(text, _)| *text).collect();
        assert_eq!(joined, line, "{language}");
        for pair in found.windows(2) {
            assert_ne!(pair[0].1, pair[1].1, "{language}: {line:?}");
        }
    }
}

#[test]
fn what_cannot_be_told_is_plain() {
    load();
    assert_eq!(tones("", &["x"]), None, "no language named");
    assert_eq!(tones("no-such-language", &["x"]), None);
    let long = "x".repeat(LONGEST_LINE + 1);
    assert_eq!(
        tones("rust", &[long.as_str()]),
        None,
        "one over the longest line"
    );
    let at = "x".repeat(LONGEST_LINE);
    assert!(tones("rust", &[at.as_str()]).is_some(), "the longest line");
    let many = vec!["x"; MOST_LINES + 1];
    assert_eq!(tones("rust", &many), None, "one over the most lines");
    assert!(
        tones("rust", &many[..MOST_LINES]).is_some(),
        "the most lines"
    );
}

#[test]
fn a_fence_names_its_language_by_its_first_word() {
    assert_eq!(token("rust,ignore"), "rust");
    assert_eq!(token("c++ title=x"), "c++");
    assert_eq!(token("{.python}"), "");
    assert_eq!(token(""), "");
    assert_eq!(tone_of("rust,no_run", "let x;", "let"), Tone::Keyword);
}

proptest! {
    #[test]
    fn any_text_is_covered_or_plain(
        language in prop::sample::select(vec!["rust", "py", "js", "html", "md", "sh", "yaml", "c"]),
        lines in prop::collection::vec("[ -~é日\\t]{0,60}", 0..6),
    ) {
        load();
        let borrowed: Vec<&str> = lines.iter().map(String::as_str).collect();
        if let Some(all) = tones(language, &borrowed) {
            prop_assert_eq!(all.len(), lines.len());
            for (line, found) in lines.iter().zip(all) {
                let mut at = 0;
                for (range, _) in found {
                    prop_assert_eq!(range.start, at);
                    prop_assert!(line.get(range.clone()).is_some(), "inside a character");
                    at = range.end;
                }
                prop_assert_eq!(at, line.len());
            }
        }
    }
}
