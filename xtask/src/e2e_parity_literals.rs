//! `check-e2e-parity` rule (a), spec literals: an e2e array literal that
//! names two or more built-in pack ids, or two or more window kinds, is a
//! hand-kept inventory that goes stale the day a pack or window is added.
//! Specs take packs from `builtinPacks()` and select them by a named role
//! predicate (`e2e/app/pack-roles.ts`); window kinds come from the app's
//! `WindowKind`.
//!
//! An array counts every string literal inside its brackets, at any depth
//! (`[{ file: "onyx" }, { file: "combat" }]` is a list of two packs), and
//! is reported once, at its opening bracket. A single pack named in a
//! comparison is not a list: rule (a) is about inventories.

use std::collections::BTreeSet;

use crate::e2e_parity::E2eFile;
use crate::e2e_parity_lex::{matching, Token};

/// The distinct members of `set` named by string literals in `toks`.
fn named<'t>(toks: &'t [Token], set: &BTreeSet<String>) -> BTreeSet<&'t str> {
    toks.iter()
        .filter_map(Token::str)
        .filter(|s| set.contains(*s))
        .collect()
}

/// Whether the `[` at `i` opens an array literal rather than an index
/// (`a[0]`, `m["onyx"]`) or a type (`string[]`).
fn opens_array(toks: &[Token], i: usize) -> bool {
    let Some(prev) = i.checked_sub(1).and_then(|p| toks.get(p)) else {
        return true;
    };
    match prev.ident() {
        Some(w) => matches!(w, "return" | "of" | "in" | "yield" | "await" | "case"),
        None => !(prev.is(')') || prev.is(']') || prev.str().is_some()),
    }
}

/// Rule (a) hits over `files`.
pub(crate) fn scan(
    files: &[E2eFile],
    packs: &BTreeSet<String>,
    kinds: &BTreeSet<String>,
) -> Vec<String> {
    let mut hits = Vec::new();
    for f in files {
        let toks = &f.toks;
        let mut i = 0;
        while i < toks.len() {
            if !(toks[i].is('[') && opens_array(toks, i)) {
                i += 1;
                continue;
            }
            let Some(end) = matching(toks, i, '[', ']') else {
                break;
            };
            let inner = &toks[i + 1..end];
            let p = named(inner, packs);
            let k = named(inner, kinds);
            let line = toks[i].line;
            if p.len() >= 2 {
                hits.push(format!(
                    "{}:{line}  lists built-in packs {p:?}: derive them (builtinPacks() and a \
                     named role predicate in e2e/app/pack-roles.ts)",
                    f.rel
                ));
            }
            if k.len() >= 2 {
                hits.push(format!(
                    "{}:{line}  lists window kinds {k:?}: derive them from the app's WindowKind \
                     (src/utils/window_kind.ts) or the windows the spec opened",
                    f.rel
                ));
            }
            i = if p.len() >= 2 || k.len() >= 2 {
                end + 1
            } else {
                i + 1
            };
        }
    }
    hits
}

#[cfg(test)]
#[path = "e2e_parity_literals_tests.rs"]
mod tests;
