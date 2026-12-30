use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use super::{may_mark, runs, written, Run};

const TO: &str = "https://example.org/x";

fn screen() -> Buffer {
    let mut buffer = Buffer::empty(Rect::new(0, 0, 20, 3));
    buffer.set_string(0, 0, "see example.org now", Style::new());
    let link = Style::new()
        .fg(Color::Rgb(1, 2, 3))
        .add_modifier(Modifier::UNDERLINED);
    buffer.set_style(Rect::new(4, 0, 11, 1), link);
    buffer.set_string(0, 1, "日本 wide", Style::new());
    buffer
}

fn text(run: &Run) -> String {
    run.cells.iter().map(|(text, _)| text.as_str()).collect()
}

#[test]
fn a_region_is_written_again_as_it_is_inside_its_mark() {
    let found = runs(&screen(), &[(Rect::new(4, 0, 11, 1), TO.to_owned())], &[]);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].x, found[0].y), (4, 0));
    assert_eq!(text(&found[0]), "example.org");
    assert_eq!(found[0].to.as_deref(), Some(TO));
    let out = written(&found);
    assert!(
        out.starts_with("\x1b7\x1b[1;5H\x1b]8;;https://example.org/x\x1b\\"),
        "{out:?}"
    );
    assert!(
        out.contains("\x1b[0;4;38;2;1;2;3me"),
        "its own style: {out:?}"
    );
    assert!(
        out.ends_with("\x1b[0m\x1b]8;;\x1b\\\x1b8"),
        "closed, cursor back: {out:?}"
    );
    assert_eq!(written(&[]), "", "nothing to say writes nothing");
}

#[test]
fn a_link_that_wraps_is_one_run_a_row_to_one_place() {
    let regions = [
        (Rect::new(15, 0, 5, 1), TO.to_owned()),
        (Rect::new(0, 1, 4, 1), TO.to_owned()),
    ];
    let found = runs(&screen(), &regions, &[]);
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|run| run.to.as_deref() == Some(TO)));
    // A wide character is one cell with its text, and its second cell is
    // not written.
    assert_eq!(text(&found[1]), "日本");
    assert_eq!(found[1].cells.len(), 2);
}

#[test]
fn a_cell_that_led_somewhere_and_no_longer_does_has_its_link_taken_off() {
    let before = [Rect::new(4, 0, 11, 1)];
    // The link is now only its first seven cells.
    let now = [(Rect::new(4, 0, 7, 1), TO.to_owned())];
    let found = runs(&screen(), &now, &before);
    let off: Vec<&Run> = found.iter().filter(|run| run.to.is_none()).collect();
    assert_eq!(off.len(), 1);
    assert_eq!((off[0].x, text(off[0]).as_str()), (11, ".org"));
    assert!(written(&found).contains("\x1b[1;12H\x1b]8;;\x1b\\"));
    // Nothing is taken off a cell that still leads there.
    let same = runs(&screen(), &[(before[0], TO.to_owned())], &before);
    assert!(same.iter().all(|run| run.to.is_some()));
}

#[test]
fn only_a_web_address_with_nothing_else_in_it_is_marked() {
    for to in ["https://example.org", "http://example.org/a?b=1#c"] {
        assert!(may_mark(to), "{to}");
    }
    for to in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "mailto:a@example.org",
        "https://example.org/\x1b]8;;https://evil.example\x1b\\",
        "https://example.org/\x07",
        "https://example.org/\n",
        "",
    ] {
        assert!(!may_mark(to), "{to:?}");
    }
    let refused = [(Rect::new(4, 0, 11, 1), "javascript:alert(1)".to_owned())];
    assert_eq!(runs(&screen(), &refused, &[]), [], "a refused address");
}

#[test]
fn a_region_past_the_screen_is_cut_to_it() {
    let found = runs(&screen(), &[(Rect::new(15, 0, 50, 9), TO.to_owned())], &[]);
    assert_eq!(found.len(), 3, "a run a row of the screen");
    assert!(found.iter().all(|run| run.x == 15));
    let off_screen = [(Rect::new(90, 90, 5, 5), TO.to_owned())];
    assert_eq!(
        runs(&screen(), &off_screen, &[]),
        [],
        "none of it is on screen"
    );
}
