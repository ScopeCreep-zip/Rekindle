//! Links as the terminal knows them: runs of cells it is told lead
//! somewhere, so that its own way of opening one works and a link that
//! wraps is one link. The cells are drawn already; they are written once
//! more, as they are, inside the mark that says where they lead.

use std::fmt::Write as _;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::text::width;

/// Cells of one row that lead to one place, or that led somewhere in the
/// frame before and lead nowhere now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// Where the cells lead; `None` to take a link off them.
    pub to: Option<String>,
    pub x: u16,
    pub y: u16,
    /// Each cell's own text and style, in order. The second cell of a wide
    /// character is not one.
    pub cells: Vec<(String, Style)>,
}

/// Whether `to` may be handed to a terminal as a link: a web address with
/// nothing in it that could end the mark or begin another.
#[must_use]
pub fn may_mark(to: &str) -> bool {
    (to.starts_with("https://") || to.starts_with("http://"))
        && !to
            .chars()
            .any(|character| character.is_control() || character == '\u{9c}')
}

/// The runs to write for this frame: every region of `now` as it is in
/// `buffer`, and every cell of `before` that no region of `now` covers,
/// with its link taken off. A terminal keeps a link on a cell until the
/// cell is written again, and a cell whose text did not change is not.
pub fn runs(buffer: &Buffer, now: &[(Rect, String)], before: &[Rect]) -> Vec<Run> {
    let cells =
        |area: Rect, keep: &dyn Fn(u16, u16) -> bool| -> Vec<(u16, u16, Vec<(String, Style)>)> {
            let area = area.intersection(buffer.area);
            let mut out: Vec<(u16, u16, Vec<(String, Style)>)> = Vec::new();
            for y in area.top()..area.bottom() {
                let mut run: Option<(u16, Vec<(String, Style)>)> = None;
                // The cells a wide character covers after its first.
                let mut covered = 0;
                for x in area.left()..area.right() {
                    if covered > 0 {
                        covered -= 1;
                        continue;
                    }
                    let Some(cell) = buffer.cell((x, y)).filter(|_| keep(x, y)) else {
                        out.extend(run.take().map(|(x, held)| (x, y, held)));
                        continue;
                    };
                    covered = width(cell.symbol()).0.saturating_sub(1);
                    let (_, held) = run.get_or_insert_with(|| (x, Vec::new()));
                    held.push((cell.symbol().to_owned(), cell.style()));
                }
                out.extend(run.take().map(|(x, held)| (x, y, held)));
            }
            out
        };
    let mut out = Vec::new();
    for area in before {
        let stale = |x: u16, y: u16| !now.iter().any(|(held, _)| held.contains((x, y).into()));
        for (x, y, cells) in cells(*area, &stale) {
            out.push(Run {
                to: None,
                x,
                y,
                cells,
            });
        }
    }
    for (area, to) in now.iter().filter(|(_, to)| may_mark(to)) {
        for (x, y, cells) in cells(*area, &|_, _| true) {
            out.push(Run {
                to: Some(to.clone()),
                x,
                y,
                cells,
            });
        }
    }
    out
}

/// The number a colour has after `base` (30 for text, 40 for ground), as
/// the parameters that select it.
fn colour(colour: Color, base: u8) -> Option<String> {
    let dim = |nth: u8| Some((base + nth).to_string());
    let bright = |nth: u8| Some((base + 60 + nth).to_string());
    match colour {
        Color::Reset => None,
        Color::Black => dim(0),
        Color::Red => dim(1),
        Color::Green => dim(2),
        Color::Yellow => dim(3),
        Color::Blue => dim(4),
        Color::Magenta => dim(5),
        Color::Cyan => dim(6),
        Color::Gray => dim(7),
        Color::DarkGray => bright(0),
        Color::LightRed => bright(1),
        Color::LightGreen => bright(2),
        Color::LightYellow => bright(3),
        Color::LightBlue => bright(4),
        Color::LightMagenta => bright(5),
        Color::LightCyan => bright(6),
        Color::White => bright(7),
        Color::Indexed(nth) => Some(format!("{};5;{nth}", base + 8)),
        Color::Rgb(r, g, b) => Some(format!("{};2;{r};{g};{b}", base + 8)),
    }
}

/// The sequence that sets `style` and nothing else.
fn rendition(style: Style) -> String {
    let mut codes = vec!["0".to_owned()];
    let weights = [
        (Modifier::BOLD, "1"),
        (Modifier::DIM, "2"),
        (Modifier::ITALIC, "3"),
        (Modifier::UNDERLINED, "4"),
        (Modifier::REVERSED, "7"),
        (Modifier::CROSSED_OUT, "9"),
    ];
    for (weight, code) in weights {
        if style.add_modifier.contains(weight) {
            codes.push(code.to_owned());
        }
    }
    codes.extend(style.fg.and_then(|text| colour(text, 30)));
    codes.extend(style.bg.and_then(|ground| colour(ground, 40)));
    format!("\x1b[{}m", codes.join(";"))
}

/// What is written to the terminal for `runs`: the cursor is put back
/// where it was, and the rendition is left reset.
#[must_use]
pub fn written(runs: &[Run]) -> String {
    if runs.is_empty() {
        return String::new();
    }
    // Save the cursor; restore it after.
    let mut out = String::from("\x1b7");
    for run in runs {
        let _ = write!(
            out,
            "\x1b[{};{}H",
            u32::from(run.y) + 1,
            u32::from(run.x) + 1
        );
        let _ = write!(
            out,
            "\x1b]8;;{}\x1b\\",
            run.to.as_deref().unwrap_or_default()
        );
        for (text, style) in &run.cells {
            out.push_str(&rendition(*style));
            out.push_str(text);
        }
        out.push_str("\x1b[0m\x1b]8;;\x1b\\");
    }
    out.push_str("\x1b8");
    out
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
