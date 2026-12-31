use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;

use super::Frames;
use crate::tokens::Theme;

/// The rows of `buffer` as text.
fn drawn(buffer: &Buffer) -> Vec<String> {
    let area = *buffer.area();
    (area.top()..area.bottom())
        .map(|y| {
            (area.left()..area.right())
                .map(|x| buffer[(x, y)].symbol().to_owned())
                .collect()
        })
        .collect()
}

fn plain() -> Theme {
    Theme::narrowest().expect("the narrowest theme")
}

#[test]
fn two_panels_side_by_side_share_one_seam() {
    let area = Rect::new(0, 0, 9, 4);
    let mut frames = Frames::new(area);
    // The second begins on the first's last column.
    frames.around(Rect::new(0, 0, 5, 4));
    frames.around(Rect::new(4, 0, 5, 4));
    let mut buffer = Buffer::empty(area);
    frames.draw(&plain(), &mut buffer);
    assert_eq!(
        drawn(&buffer),
        ["+---+---+", "|   |   |", "|   |   |", "+---+---+"]
    );
}

#[test]
fn every_joint_has_its_own_mark_where_the_terminal_shows_them() {
    use crate::tokens::{Depth, Glyphs};
    let theme = Theme::load("rekindle-dark", Depth::TrueColour, Glyphs::UNICODE).expect("loads");
    let area = Rect::new(0, 0, 5, 5);
    let mut frames = Frames::new(area);
    frames.around(area);
    frames.row(2, 0, 5);
    frames.column(2, 0, 5);
    let mut buffer = Buffer::empty(area);
    frames.draw(&theme, &mut buffer);
    assert_eq!(
        drawn(&buffer),
        ["╭─┬─╮", "│ │ │", "├─┼─┤", "│ │ │", "╰─┴─╯"]
    );
}

#[test]
fn a_label_is_written_over_the_line_and_a_line_outside_the_area_is_not_drawn() {
    let area = Rect::new(2, 1, 8, 3);
    let mut frames = Frames::new(area);
    frames.around(area);
    // Past every edge: nothing is marked, and nothing panics.
    frames.row(0, 0, 40);
    frames.column(30, 0, 40);
    frames.label(Position { x: 4, y: 1 }, " ab ", Style::new());
    let mut buffer = Buffer::empty(Rect::new(0, 0, 12, 5));
    frames.draw(&plain(), &mut buffer);
    let rows = drawn(&buffer);
    assert_eq!(rows[0].trim(), "");
    assert_eq!(rows[1], "  +- ab -+  ");
    assert_eq!(rows[3], "  +------+  ");
}

#[test]
fn a_frame_crossing_the_buffer_edge_clips_lines_and_labels() {
    let mut frames = Frames::new(Rect::new(0, 33, 58, 5));
    frames.around(Rect::new(0, 33, 58, 5));
    frames.label(Position { x: 0, y: 37 }, "below", Style::new());
    frames.label(Position { x: 57, y: 36 }, "end", Style::new());
    let mut buffer = Buffer::empty(Rect::new(0, 0, 58, 37));
    frames.draw(&plain(), &mut buffer);
    assert_eq!(buffer[(0, 36)].symbol(), "|");
    assert_eq!(buffer[(57, 36)].symbol(), "e");
}

#[test]
fn labels_cannot_spill_outside_their_frame_into_an_adjacent_panel() {
    let area = Rect::new(2, 1, 4, 3);
    let mut frames = Frames::new(area);
    frames.around(area);
    frames.label(Position { x: 4, y: 1 }, "long title", Style::new());
    frames.label(Position { x: 0, y: 0 }, "outside", Style::new());
    let mut buffer = Buffer::empty(Rect::new(0, 0, 12, 5));
    frames.draw(&plain(), &mut buffer);
    assert_eq!(buffer[(4, 1)].symbol(), "l");
    assert_eq!(buffer[(5, 1)].symbol(), "o");
    assert_eq!(buffer[(6, 1)].symbol(), " ");
    assert_eq!(buffer[(0, 0)].symbol(), " ");
}
