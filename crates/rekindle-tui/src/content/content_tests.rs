use proptest::prelude::*;

use super::{render, Rendered, Role, DEEPEST};
use crate::text::{width, Cells};
use crate::tokens::Glyphs;

fn shown(rendered: &Rendered) -> Vec<String> {
    rendered
        .rows
        .iter()
        .map(|row| row.pieces.iter().map(|piece| piece.text.as_str()).collect())
        .collect()
}

fn at(source: &str, cells: u16) -> Vec<String> {
    shown(&render(source, Cells(cells), Glyphs::ASCII))
}

#[test]
fn markup_is_not_shown_and_what_it_means_is() {
    let rendered = render(
        "a **bold** and *soft* and `code` word",
        Cells(60),
        Glyphs::ASCII,
    );
    assert_eq!(shown(&rendered), ["a bold and soft and code word"]);
    let look = |text: &str| {
        let row = rendered.rows.first().expect("a row");
        row.pieces
            .iter()
            .find(|piece| piece.text == text)
            .map(|piece| piece.look)
    };
    assert!(look("bold").is_some_and(|look| look.strong));
    assert!(look("soft").is_some_and(|look| look.emphasis));
    assert!(look("code").is_some_and(|look| look.code));
    assert!(look("a ").is_some_and(|look| !look.strong && !look.emphasis && !look.code));
}

#[test]
fn a_heading_is_its_text_and_blocks_stand_apart() {
    let rendered = render("# Release notes\n\nIt ships.", Cells(40), Glyphs::ASCII);
    assert_eq!(shown(&rendered), ["Release notes", "", "It ships."]);
    let heading = rendered.rows.first().and_then(|row| row.pieces.first());
    assert_eq!(heading.map(|piece| piece.look.role), Some(Role::Heading));
}

#[test]
fn a_list_hangs_under_its_text_and_a_task_shows_its_state() {
    assert_eq!(
        at("- one two three four\n- [x] done\n- [ ] open", 12),
        ["- one two", "  three four", "[x] done", "[ ] open"]
    );
    assert_eq!(at("3. third\n4. fourth", 20), ["3. third", "4. fourth"]);
}

#[test]
fn a_quotation_keeps_its_bar_on_every_row() {
    assert_eq!(at("> one two three", 9), ["| one two", "| three"]);
}

#[test]
fn an_alert_says_its_kind_in_a_word() {
    let rows = at("> [!WARNING]\n> The key rotates at noon.", 40);
    assert_eq!(rows, ["| Warning", "| The key rotates at noon."]);
    // A quotation that is no alert has no word added, and the row between
    // two of its paragraphs keeps the bar.
    assert_eq!(at("> plain", 40), ["| plain"]);
    assert_eq!(at("> one\n>\n> two", 40), ["| one", "|", "| two"]);
}

#[test]
fn code_keeps_every_space_and_its_language_is_a_label() {
    let rendered = render("```rust\nlet  x = 1;\n    y\n```", Cells(30), Glyphs::ASCII);
    assert_eq!(shown(&rendered), ["rust", "let  x = 1;", "    y"]);
    assert!(rendered.rows.iter().all(|row| row.code));
    let label = rendered.rows.first().and_then(|row| row.pieces.first());
    assert_eq!(label.map(|piece| piece.look.role), Some(Role::Chrome));
    // A line too long for the pane is broken, not cut.
    assert_eq!(at("```\nabcdefgh\n```", 3), ["abc", "def", "gh"]);
}

#[test]
fn a_link_shows_where_it_goes() {
    let rendered = render(
        "see [the run](https://example.org/412) now",
        Cells(80),
        Glyphs::ASCII,
    );
    assert_eq!(
        shown(&rendered),
        ["see the run (https://example.org/412) now"]
    );
    assert_eq!(rendered.links.len(), 1);
    let link = rendered.links.first().expect("a link");
    assert_eq!(
        (link.to.as_str(), link.rows.clone()),
        ("https://example.org/412", 0..1)
    );
    // A link that is its own address is said once.
    assert_eq!(at("<https://example.org>", 80), ["https://example.org"]);
}

#[test]
fn raw_html_is_the_text_it_is() {
    assert_eq!(at("a <b onclick=x>b</b>", 80), ["a <b onclick=x>b</b>"]);
}

#[test]
fn a_table_wraps_inside_its_cells_and_cuts_nothing() {
    let source = "| name | what it does |\n|---|---|\n| split | shows this again beside |";
    let wide = at(source, 60);
    assert_eq!(
        wide.first().map(String::as_str),
        Some("name  | what it does")
    );
    assert!(wide
        .get(1)
        .is_some_and(|rule| rule.chars().all(|c| c == '-')));
    let narrow = at(source, 20);
    assert!(narrow.len() > wide.len(), "narrower is taller: {narrow:?}");
    for row in &narrow {
        assert!(width(row) <= Cells(20), "{row:?}");
    }
    let all: String = narrow.join(" ");
    for word in ["shows", "this", "again", "beside"] {
        assert!(all.contains(word), "{word} is still there: {narrow:?}");
    }
}

#[test]
fn what_is_copied_is_what_was_written() {
    let source = "one **two** three\n\n- four `five`";
    let rendered = render(source, Cells(40), Glyphs::ASCII);
    assert_eq!(rendered.copy(source, 0..1), "one **two** three");
    assert_eq!(rendered.copy(source, 2..3), "four `five`");
    assert_eq!(
        rendered.copy(source, 0..3),
        "one **two** three\n\n- four `five`"
    );
    // The empty row between blocks shows nothing of it.
    assert_eq!(rendered.copy(source, 1..2), "");
    assert_eq!(rendered.copy(source, 7..9), "");
}

#[test]
fn nesting_past_the_bound_is_shown_as_the_text_it_is() {
    let deep = format!("{}deep", "> ".repeat(DEEPEST + 1));
    assert_eq!(at(&deep, 200), std::slice::from_ref(&deep));
    let allowed = format!("{}fine", "> ".repeat(DEEPEST));
    assert_eq!(at(&allowed, 200), [format!("{}fine", "| ".repeat(DEEPEST))]);
}

/// Markdown as people and as attackers write it.
fn any_source() -> impl Strategy<Value = String> {
    let part = prop_oneof![
        6 => "[a-z ]{1,9}",
        1 => "[日本語]{1,3}",
        1 => Just("**".to_owned()),
        1 => Just("*".to_owned()),
        1 => Just("`".to_owned()),
        1 => Just("\n".to_owned()),
        1 => Just("\n\n".to_owned()),
        1 => Just("\n- ".to_owned()),
        1 => Just("\n> ".to_owned()),
        1 => Just("\n```\n".to_owned()),
        1 => Just("\n| a | b |\n|---|---|\n| c | d |\n".to_owned()),
        1 => Just("[x](y)".to_owned()),
        1 => Just("<i>".to_owned()),
        1 => Just("\\*".to_owned()),
        1 => Just("&amp;".to_owned()),
        1 => Just("e\u{0301}".to_owned()),
        1 => Just("👩‍👩‍👧".to_owned()),
    ];
    proptest::collection::vec(part, 0..24).prop_map(|parts| parts.concat())
}

proptest! {
    #[test]
    fn any_text_lays_out_at_any_width(source in any_source(), cells in 1u16..60) {
        let rendered = render(&source, Cells(cells), Glyphs::ASCII);
        // The same text at the same width is the same rows.
        prop_assert_eq!(&rendered, &render(&source, Cells(cells), Glyphs::ASCII));
        for row in &rendered.rows {
            for piece in &row.pieces {
                // A piece that shows something written names bytes that are there.
                if let Some(range) = &piece.source {
                    prop_assert!(source.get(range.clone()).is_some(), "{range:?} of {source:?}");
                }
                prop_assert!(!piece.text.contains('\n'));
            }
        }
        for link in &rendered.links {
            prop_assert!(link.rows.end <= rendered.rows.len());
        }
        let whole = rendered.copy(&source, 0..rendered.rows.len());
        prop_assert!(source.contains(whole));
    }

    /// Whatever a message says, what it offers to open is an address of
    /// the web with nothing in it that acts on a terminal.
    #[test]
    fn only_an_address_of_the_web_is_a_link(
        scheme in prop_oneof![
            Just("https"), Just("http"), Just("javascript"), Just("file"), Just("data"),
            Just("vbscript"), Just("ssh"), Just("mailto"), Just(""),
        ],
        rest in "[a-z0-9./?=&%#:@\\x1b\\x07 -]{0,24}",
        bare in any::<bool>(),
    ) {
        let address = format!("{scheme}://{rest}");
        let source = if bare {
            format!("see {address} now")
        } else {
            format!("see [this]({address}) now")
        };
        for to in super::links(&source) {
            prop_assert!(
                to.starts_with("https://") || to.starts_with("http://"),
                "{to:?} from {source:?}"
            );
            prop_assert!(!to.chars().any(char::is_control), "{to:?}");
            prop_assert!(!to.contains(' '), "{to:?}");
        }
        let rendered = render(&source, Cells(40), Glyphs::ASCII);
        for to in &rendered.targets {
            prop_assert!(to.starts_with("https://") || to.starts_with("http://"), "{to:?}");
            prop_assert!(!to.chars().any(char::is_control), "{to:?}");
        }
    }

    #[test]
    fn prose_is_no_wider_than_asked(words in "[a-z ]{0,200}", cells in 1u16..60) {
        for row in at(&words, cells) {
            prop_assert!(width(&row) <= Cells(cells), "{row:?} in {cells}");
        }
    }
}
