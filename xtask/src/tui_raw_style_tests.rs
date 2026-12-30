use super::fault;

#[test]
fn a_colour_or_a_drawn_mark_in_code_is_a_fault() {
    for line in [
        "let style = Style::new().fg(Color::Red);",
        "    buffer.set_string(x, y, \"\u{2502}\", style);",
        "let bar = '\u{258c}';",
        "let level = \"\u{2801}\u{2803}\";",
    ] {
        assert!(fault(line).is_some(), "{line}");
    }
}

#[test]
fn tokens_glyphs_and_prose_are_not() {
    for line in [
        "let style = theme.text(Token::Muted);",
        "let bar = theme.glyph(Glyph::Bar);",
        "// The seam is drawn as \u{2502} where fills do not show.",
        "let mark = '>'; // \u{25b8} on a terminal with the glyph",
        "use crate::tokens::{Glyph, Theme, Token};",
        "",
    ] {
        assert_eq!(fault(line), None, "{line}");
    }
}
