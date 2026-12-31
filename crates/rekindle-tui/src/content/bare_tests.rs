use super::find;
use crate::content::{links, render};
use crate::text::Cells;
use crate::tokens::Glyphs;

fn found(text: &str) -> Option<&str> {
    find(text).and_then(|range| text.get(range))
}

#[test]
fn an_address_ends_before_the_punctuation_of_its_sentence() {
    assert_eq!(
        found("See https://example.org/runs/412."),
        Some("https://example.org/runs/412")
    );
    assert_eq!(
        found("(http://example.org/a)"),
        Some("http://example.org/a")
    );
    assert_eq!(
        found("https://example.org/a?b=1&c=2, then"),
        Some("https://example.org/a?b=1&c=2")
    );
    assert_eq!(
        found("at https://example.org/é/日 now"),
        Some("https://example.org/é/日")
    );
    assert_eq!(
        found("**https://example.org**"),
        Some("https://example.org")
    );
}

#[test]
fn what_only_looks_like_an_address_is_not_one() {
    assert_eq!(found("https://"), None);
    assert_eq!(found("https://."), None);
    assert_eq!(found("xhttps://example.org"), None, "inside a word");
    assert_eq!(found("ftp://example.org javascript:alert(1)"), None);
    assert_eq!(found(""), None);
    // The first that is one is found past one that is not.
    assert_eq!(
        found("ahttps://no https://yes.example"),
        Some("https://yes.example")
    );
}

#[test]
fn every_link_of_a_message_is_listed_once_paragraph_by_paragraph() {
    let source = "First https://one.example, then [two](https://two.example) and\n\n\
                  again https://one.example and <https://three.example>.";
    // Within a paragraph, the links markdown marks come before the
    // addresses written out.
    assert_eq!(
        links(source),
        [
            "https://two.example",
            "https://one.example",
            "https://three.example"
        ]
    );
    let none: [String; 0] = [];
    assert_eq!(links("no link, and `https://in.code` is code"), none);
    assert_eq!(links("```\nhttps://in.a.block\n```"), none);
}

#[test]
fn an_address_in_prose_is_shown_as_a_link_and_copies_as_written() {
    let source = "See https://example.org/x now";
    let rendered = render(source, Cells(60), Glyphs::ASCII);
    let pieces = &rendered.rows[0].pieces;
    let link = pieces.iter().find(|piece| piece.look.link).expect("a link");
    assert_eq!(link.text, "https://example.org/x");
    assert_eq!(
        source.get(link.source.clone().expect("written")),
        Some("https://example.org/x")
    );
    assert_eq!(rendered.copy(source, 0..1), source);
    assert_eq!(rendered.links.len(), 1);
    assert_eq!(rendered.links[0].to, "https://example.org/x");
}
