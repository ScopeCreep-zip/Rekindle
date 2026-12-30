//! Blocks into rows, for one width. Prose is wrapped between words, code
//! between characters with every space kept, a table inside its cells.

use std::ops::Range;

use super::blocks::{Block, Parsed, Run, Within};
use super::code::Tone;
use super::{Link, Look, Piece, Rendered, Role, Row};
use crate::text::{wrap, Cells, Wrap};
use crate::tokens::{Glyph, Glyphs};

/// The narrowest a table's column is made.
const NARROWEST: usize = 3;

fn cells_of(text: &str) -> usize {
    usize::from(crate::text::width(text).0)
}

fn chrome(text: impl Into<String>) -> Piece {
    Piece {
        text: text.into(),
        look: Look {
            role: Role::Chrome,
            ..Look::default()
        },
        source: None,
    }
}

/// What stands before a block's first row, and before each row after it:
/// a bar a quotation, and a list's mark with a hang of its width.
fn prefixes(within: &[Within], glyphs: Glyphs) -> (Vec<Piece>, Vec<Piece>) {
    let (mut first, mut rest) = (Vec::new(), Vec::new());
    for inside in within {
        match inside {
            Within::Quote => {
                let bar = format!("{} ", glyphs.of(Glyph::Quote));
                first.push(chrome(bar.clone()));
                rest.push(chrome(bar));
            }
            Within::Item { mark, first: leads } => {
                let shown = match mark.as_str() {
                    "" => glyphs.of(Glyph::Dot).to_owned(),
                    "[x]" => glyphs.of(Glyph::Checked).to_owned(),
                    "[ ]" => glyphs.of(Glyph::Unchecked).to_owned(),
                    written => written.to_owned(),
                };
                let hang = " ".repeat(cells_of(&shown) + 1);
                first.push(chrome(if *leads {
                    format!("{shown} ")
                } else {
                    hang.clone()
                }));
                rest.push(chrome(hang));
            }
        }
    }
    (first, rest)
}

fn width_of(pieces: &[Piece]) -> usize {
    pieces.iter().map(|piece| cells_of(&piece.text)).sum()
}

/// The bytes of what was written that `part` of `run`'s text shows. Where
/// the run shows its bytes as they are, the part's own; where it does not
/// (an escape, an entity), the whole run's.
fn source_of(run: &Run, part: &Range<usize>, source: &str) -> Option<Range<usize>> {
    let whole = run.source.clone()?;
    let verbatim = source.get(whole.clone()) == Some(run.text.as_str());
    Some(if verbatim {
        whole.start + part.start..whole.start + part.end
    } else {
        whole
    })
}

/// The rows of `runs` wrapped as `mode` in `room` cells, each after its
/// prefix.
fn wrapped(
    runs: &[Run],
    mode: Wrap,
    room: usize,
    prefix: &(Vec<Piece>, Vec<Piece>),
    source: &str,
) -> Vec<Row> {
    let shown: String = runs.iter().map(|run| run.text.as_str()).collect();
    let room = Cells(u16::try_from(room.max(1)).unwrap_or(u16::MAX));
    let mut rows = Vec::new();
    for (at, range) in wrap(&shown, room, mode).into_iter().enumerate() {
        let lead = if at == 0 { &prefix.0 } else { &prefix.1 };
        let mut pieces = lead.clone();
        let mut start = 0;
        for run in runs {
            let end = start + run.text.len();
            let part = range.start.max(start)..range.end.min(end);
            if part.start < part.end {
                let inside = part.start - start..part.end - start;
                if let Some(text) = run.text.get(inside.clone()) {
                    pieces.push(Piece {
                        text: text.to_owned(),
                        look: run.look,
                        source: source_of(run, &inside, source),
                    });
                }
            }
            start = end;
        }
        rows.push(Row {
            pieces,
            code: mode == Wrap::Code,
        });
    }
    rows
}

/// A table: every column as wide as the widest thing in it, the widest
/// narrowed first when the table does not fit, and text wrapped inside its
/// cell. Nothing is cut.
fn table(
    rows: &[Vec<Vec<Run>>],
    room: usize,
    prefix: &(Vec<Piece>, Vec<Piece>),
    glyphs: Glyphs,
) -> Vec<Row> {
    let seam = format!(" {} ", glyphs.of(Glyph::Seam));
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return Vec::new();
    }
    let said = |cell: &Vec<Run>| -> String { cell.iter().map(|run| run.text.as_str()).collect() };
    let mut widths = vec![1usize; columns];
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cells_of(&said(cell)));
        }
    }
    let seams = cells_of(&seam) * (columns - 1);
    while widths.iter().sum::<usize>() + seams > room {
        let Some(widest) = widths.iter_mut().max().filter(|width| **width > NARROWEST) else {
            break;
        };
        *widest -= 1;
    }
    let mut out = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let lines: Vec<(String, Vec<Range<usize>>, Option<Range<usize>>)> = widths
            .iter()
            .enumerate()
            .map(|(column, width)| {
                let cell = row.get(column);
                let text = cell.map_or_default(said);
                let cells = Cells(u16::try_from(*width).unwrap_or(u16::MAX));
                let ranges = wrap(&text, cells, Wrap::Prose);
                let from = cell
                    .into_iter()
                    .flatten()
                    .filter_map(|run| run.source.clone());
                let source =
                    from.reduce(|all, next| all.start.min(next.start)..all.end.max(next.end));
                (text, ranges, source)
            })
            .collect();
        let look = Look {
            strong: at == 0,
            ..Look::default()
        };
        let height = lines
            .iter()
            .map(|(_, ranges, _)| ranges.len())
            .max()
            .unwrap_or(1);
        for line in 0..height {
            let mut pieces = if out.is_empty() {
                prefix.0.clone()
            } else {
                prefix.1.clone()
            };
            for (column, (text, ranges, source)) in lines.iter().enumerate() {
                if column > 0 {
                    pieces.push(chrome(seam.clone()));
                }
                let shown = ranges
                    .get(line)
                    .and_then(|range| text.get(range.clone()))
                    .unwrap_or_default();
                if !shown.is_empty() {
                    pieces.push(Piece {
                        text: shown.to_owned(),
                        look,
                        source: source.clone(),
                    });
                }
                let width = widths.get(column).copied().unwrap_or(0);
                let pad = width.saturating_sub(cells_of(shown));
                if pad > 0 && column + 1 < columns {
                    pieces.push(chrome(" ".repeat(pad)));
                }
            }
            out.push(Row {
                pieces,
                code: false,
            });
        }
        // One rule, under the head.
        if at == 0 {
            let across = widths.iter().sum::<usize>() + seams;
            let mut pieces = prefix.1.clone();
            pieces.push(chrome(glyphs.of(Glyph::Rule).repeat(across.min(room))));
            out.push(Row {
                pieces,
                code: false,
            });
        }
    }
    out
}

/// A line of code as one run a part, each with its tone and the bytes of
/// what was written that it shows. A part that cannot be cut from the line
/// leaves the line as it is. Where the line does not show its bytes as
/// they were written, every part stands for the whole line's.
fn toned(line: &Run, parts: &[(Range<usize>, Tone)], source: &str) -> Vec<Run> {
    let whole = line.source.as_ref();
    let verbatim = whole.is_some_and(|whole| source.get(whole.clone()) == Some(line.text.as_str()));
    let cut: Option<Vec<Run>> = parts
        .iter()
        .map(|(range, tone)| {
            Some(Run {
                text: line.text.get(range.clone())?.to_owned(),
                look: Look {
                    tone: *tone,
                    ..line.look
                },
                source: whole.map(|whole| {
                    if verbatim {
                        whole.start + range.start..whole.start + range.end
                    } else {
                        whole.clone()
                    }
                }),
            })
        })
        .collect();
    cut.unwrap_or_else(|| vec![line.clone()])
}

fn in_item(within: &[Within]) -> bool {
    within
        .iter()
        .any(|inside| matches!(inside, Within::Item { .. }))
}

/// Whether `block` is only words of ours: an alert's kind.
fn is_label(block: &Block) -> bool {
    match block {
        Block::Text { runs, .. } => runs.iter().all(|run| run.look.role == Role::Chrome),
        Block::Code { .. } | Block::Table { .. } | Block::Rule => false,
    }
}

fn within_of(block: &Block) -> &[Within] {
    match block {
        Block::Text { within, .. } | Block::Code { within, .. } | Block::Table { within, .. } => {
            within
        }
        Block::Rule => &[],
    }
}

/// Every block as rows, with one empty row between blocks that are not
/// items of one list.
pub(super) fn lay_out(parsed: &Parsed, source: &str, cells: Cells, glyphs: Glyphs) -> Rendered {
    let all = usize::from(cells).max(1);
    let mut rendered = Rendered::default();
    let mut placed: Vec<Range<usize>> = Vec::with_capacity(parsed.blocks.len());
    let mut before: Option<&Block> = None;
    for block in &parsed.blocks {
        // Blocks stand a row apart, except the items of one list, and a
        // label and what it labels. Inside a quotation the row between two
        // of its blocks keeps the bar, so the quotation reads as one.
        let apart = before.is_some_and(|before| {
            let one_list = in_item(within_of(before)) && in_item(within_of(block));
            !(one_list || is_label(before))
        });
        if apart {
            let quotes = |block: &Block| {
                let within = within_of(block).iter();
                within
                    .take_while(|inside| **inside == Within::Quote)
                    .count()
            };
            let shared = before.map_or(0, quotes).min(quotes(block));
            let bar = glyphs.of(Glyph::Quote);
            rendered.rows.push(Row {
                pieces: (0..shared).map(|_| chrome(bar)).collect(),
                code: false,
            });
        }
        let start = rendered.rows.len();
        let prefix = prefixes(within_of(block), glyphs);
        let room = all.saturating_sub(width_of(&prefix.0)).max(1);
        match block {
            Block::Text { runs, .. } => {
                rendered
                    .rows
                    .extend(wrapped(runs, Wrap::Prose, room, &prefix, source));
            }
            Block::Code {
                lines, language, ..
            } => {
                // Its language is a quiet label, never part of the code.
                if !language.is_empty() {
                    let mut pieces = prefix.0.clone();
                    pieces.push(chrome(language.clone()));
                    rendered.rows.push(Row { pieces, code: true });
                }
                let hang = (prefix.1.clone(), prefix.1.clone());
                let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
                let tones = super::code::tones(language, &texts);
                for (at, line) in lines.iter().enumerate() {
                    let parts = tones.as_ref().and_then(|tones| tones.get(at));
                    let runs = parts
                        .map_or_else(|| vec![line.clone()], |parts| toned(line, parts, source));
                    rendered
                        .rows
                        .extend(wrapped(&runs, Wrap::Code, room, &hang, source));
                }
            }
            Block::Table { rows, .. } => {
                rendered.rows.extend(table(rows, room, &prefix, glyphs));
            }
            Block::Rule => {
                let rule = chrome(glyphs.of(Glyph::Rule).repeat(all));
                rendered.rows.push(Row {
                    pieces: vec![rule],
                    code: false,
                });
            }
        }
        placed.push(start..rendered.rows.len());
        before = Some(block);
    }
    rendered.targets.clone_from(&parsed.targets);
    rendered.links = parsed
        .links
        .iter()
        .filter_map(|(block, to)| {
            Some(Link {
                to: to.clone(),
                rows: placed.get(*block)?.clone(),
            })
        })
        .collect();
    rendered
}
