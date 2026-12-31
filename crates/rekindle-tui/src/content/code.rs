//! What the parts of a line of code are, by the grammar of its language.
//! Every call into the grammar library is in this file.
//!
//! The grammars take long enough to unpack that a frame must not wait for
//! them: [`load`] is called off the draw path, and until it returns code
//! is shown plain.

use std::ops::Range;
use std::sync::OnceLock;

use syntect::parsing::{ParseState, Scope, ScopeStack, ScopeStackOp, SyntaxSet};

/// What a part of a line of code is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Tone {
    #[default]
    Plain,
    Comment,
    /// A word of the language itself.
    Keyword,
    /// A value written out: a string, a number, a constant.
    Literal,
}

/// The most lines of one block that are parsed. A longer block is plain.
pub const MOST_LINES: usize = 2_000;

/// The longest line, in bytes, that is parsed. A block with a longer one
/// is plain: one regex search is at worst linear in its line, and a line
/// is searched many times.
pub const LONGEST_LINE: usize = 2_000;

/// A grammar's names for the parts of code, most particular first: the
/// first that is a prefix of a part's name says its tone.
const SCOPE_TONES: [(&str, Tone); 9] = [
    ("comment", Tone::Comment),
    ("string", Tone::Literal),
    ("constant", Tone::Literal),
    // `=`, `+`, `->`: marks, not words.
    ("keyword.operator", Tone::Plain),
    ("keyword", Tone::Keyword),
    ("storage", Tone::Keyword),
    ("variable.language", Tone::Keyword),
    ("meta", Tone::Plain),
    ("source", Tone::Plain),
];

struct Grammars {
    set: SyntaxSet,
    classes: Vec<(Scope, Tone)>,
}

static GRAMMARS: OnceLock<Grammars> = OnceLock::new();

/// Unpack the grammars. Blocks for tens of milliseconds the first time
/// and returns at once after it.
pub fn load() {
    GRAMMARS.get_or_init(|| Grammars {
        set: SyntaxSet::load_defaults_newlines(),
        classes: SCOPE_TONES
            .iter()
            .filter_map(|(name, tone)| Some((Scope::new(name).ok()?, *tone)))
            .collect(),
    });
}

/// Whether [`load`] has returned, so that code is shown by its parts.
pub fn ready() -> bool {
    GRAMMARS.get().is_some()
}

impl Grammars {
    /// The tone of a part inside `stack`, outermost first: what the
    /// innermost name that says anything says.
    fn tone(&self, stack: &[Scope]) -> Tone {
        stack
            .iter()
            .rev()
            .find_map(|inside| {
                let mut classes = self.classes.iter();
                classes.find_map(|(class, tone)| class.is_prefix_of(*inside).then_some(*tone))
            })
            .unwrap_or_default()
    }
}

/// The word a fence names its language by: `rust` of `rust,ignore`.
fn token(language: &str) -> &str {
    let end = language
        .find(|character: char| !(character.is_alphanumeric() || "+#-_.".contains(character)))
        .unwrap_or(language.len());
    language.get(..end).unwrap_or_default()
}

/// The parts of each of `lines`, as byte ranges of the line with the tone
/// of each, in order and covering the line. `None` when the block is shown
/// plain: before [`load`], for a language with no grammar, for a block
/// over [`MOST_LINES`] or a line over [`LONGEST_LINE`], or when the
/// grammar fails on it.
pub(super) fn tones(language: &str, lines: &[&str]) -> Option<Vec<Vec<(Range<usize>, Tone)>>> {
    let grammars = GRAMMARS.get()?;
    let named = token(language);
    if named.is_empty() || lines.len() > MOST_LINES {
        return None;
    }
    if lines.iter().any(|line| line.len() > LONGEST_LINE) {
        return None;
    }
    let syntax = grammars.set.find_syntax_by_token(named)?;
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut all = Vec::with_capacity(lines.len());
    for line in lines {
        // The grammars are the ones whose lines end in a newline.
        let fed = format!("{line}\n");
        let ops = parse(&mut state, &fed, &grammars.set)?;
        let mut parts: Vec<(Range<usize>, Tone)> = Vec::new();
        let mut from = 0;
        for (at, op) in &ops {
            let at = (*at).min(line.len());
            push(&mut parts, from..at, grammars.tone(stack.as_slice()));
            stack.apply(op).ok()?;
            from = at;
        }
        push(
            &mut parts,
            from..line.len(),
            grammars.tone(stack.as_slice()),
        );
        all.push(parts);
    }
    Some(all)
}

/// One line through the grammar: where the names of its parts change.
/// The one place the library's parse is called.
fn parse(
    state: &mut ParseState,
    line: &str,
    set: &SyntaxSet,
) -> Option<Vec<(usize, ScopeStackOp)>> {
    state.parse_line(line, set).ok()
}

/// Add `range` in `tone`, joined to the part before it when that has the
/// same tone. An empty range adds nothing.
fn push(parts: &mut Vec<(Range<usize>, Tone)>, range: Range<usize>, tone: Tone) {
    if range.is_empty() {
        return;
    }
    match parts.last_mut() {
        Some((last, same)) if *same == tone && last.end == range.start => last.end = range.end,
        _ => parts.push((range, tone)),
    }
}

#[cfg(test)]
#[path = "code_tests.rs"]
mod tests;
