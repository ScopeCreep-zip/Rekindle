//! An address written out in prose with no markup around it. Markdown
//! leaves it as letters; here it is made a link like any other, so it is
//! shown as one and can be opened.

use std::ops::Range;

use super::blocks::{numbered, Block, Parsed, Run};
use super::{Look, Role};

/// The beginnings an address is known by.
const SCHEMES: [&str; 2] = ["https://", "http://"];

/// Whether `to` is an address that may be opened: one of the web, with
/// something after its beginning and nothing in it that acts on a terminal
/// or ends an address.
pub(super) fn is_address(to: &str) -> bool {
    SCHEMES
        .iter()
        .any(|scheme| to.len() > scheme.len() && to.starts_with(scheme))
        && !to
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
}

/// What ends a sentence or closes a bracket around an address, and so is
/// not the address's own last character.
const AFTER: &str = ".,;:!?)]}>'\"*_~";

/// The first address in `text`, as its bytes. It begins where a word
/// begins, runs to the next space or bracket that cannot be in one, and
/// does not end in punctuation.
fn find(text: &str) -> Option<Range<usize>> {
    let mut from = 0;
    loop {
        let rest = text.get(from..)?;
        let (at, scheme) = SCHEMES
            .iter()
            .filter_map(|scheme| Some((rest.find(scheme)?, *scheme)))
            .min_by_key(|(at, _)| *at)?;
        let start = from + at;
        let begins_a_word = text
            .get(..start)
            .and_then(|before| before.chars().next_back())
            .is_none_or(|before| !before.is_alphanumeric());
        let tail = text.get(start..)?;
        let stop = tail
            .find(|character: char| {
                character.is_whitespace() || character.is_control() || "<>\"`".contains(character)
            })
            .unwrap_or(tail.len());
        let address = tail
            .get(..stop)?
            .trim_end_matches(|last| AFTER.contains(last));
        if begins_a_word && address.len() > scheme.len() {
            return Some(start..start + address.len());
        }
        from = start + scheme.len();
    }
}

/// `run` as runs, each address in it a link. `found` is told each address.
fn split(run: Run, source: &str, out: &mut Vec<Run>, found: &mut impl FnMut(&str) -> u16) {
    let prose = matches!(run.look.role, Role::Body | Role::Heading);
    if !prose || run.look.link || run.look.code {
        out.push(run);
        return;
    }
    let verbatim = run
        .source
        .as_ref()
        .is_some_and(|whole| source.get(whole.clone()) == Some(run.text.as_str()));
    let part = |range: Range<usize>, look: Look| {
        Some(Run {
            text: run.text.get(range.clone())?.to_owned(),
            look,
            source: run.source.as_ref().map(|whole| {
                if verbatim {
                    whole.start + range.start..whole.start + range.end
                } else {
                    whole.clone()
                }
            }),
        })
    };
    let mut at = 0;
    while let Some(address) = run.text.get(at..).and_then(find) {
        let address = at + address.start..at + address.end;
        if let Some(before) = part(at..address.start, run.look).filter(|run| !run.text.is_empty()) {
            out.push(before);
        }
        if let Some(to) = run.text.get(address.clone()) {
            let link = Look {
                link: true,
                to: found(to),
                ..run.look
            };
            out.extend(part(address.clone(), link));
        }
        at = address.end;
    }
    if at == 0 {
        out.push(run);
    } else if let Some(rest) = part(at..run.text.len(), run.look).filter(|run| !run.text.is_empty())
    {
        out.push(rest);
    }
}

/// Make every address written out in the prose of `parsed` a link.
pub(super) fn mark(parsed: &mut Parsed, source: &str) {
    let Parsed {
        blocks,
        links,
        targets,
    } = parsed;
    for (index, block) in blocks.iter_mut().enumerate() {
        let mut found = |address: &str| {
            links.push((index, address.to_owned()));
            numbered(targets, address)
        };
        let mut marked = |runs: &mut Vec<Run>| {
            let mut out = Vec::with_capacity(runs.len());
            for run in runs.drain(..) {
                split(run, source, &mut out, &mut found);
            }
            *runs = out;
        };
        match block {
            Block::Text { runs, .. } => marked(runs),
            Block::Table { rows, .. } => rows.iter_mut().flatten().for_each(marked),
            Block::Code { .. } | Block::Rule => {}
        }
    }
    links.sort_by_key(|(block, _)| *block);
}

#[cfg(test)]
#[path = "bare_tests.rs"]
mod tests;
