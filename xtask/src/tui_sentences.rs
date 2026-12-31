//! `check-tui-sentences`: what the terminal client says is written in its
//! tables of words and nowhere else.
//!
//! A sentence written where it is drawn is said two ways sooner or later,
//! and cannot be read through, translated or told to an agent as one list.
//! The tables are `words.rs` and its `words_*.rs`, the action table (`input/action.rs`: every
//! action's label and help), the pages (`overlay/page.rs` and
//! `overlay/page/`: a page is nothing but its rows' words) and the table
//! of what is known of the terminal (`term/caps.rs`, which the doctor page
//! lists row by row).
//!
//! Every string literal is inspected through the token stream, macro
//! arguments included. A literal is a sentence when it begins with a
//! capital letter and holds a space. What is logged, expected or returned
//! as an error begins in lower case by the workspace's convention and is
//! not shown to a person as it stands.

use std::path::Path;

use anyhow::{anyhow, Result};

use crate::{literals, walk_source_files};

const CRATE: &str = "crates/rekindle-tui/src";

/// The tables, and the command line's own description of itself.
const TABLES: &[&str] = &[
    "crates/rekindle-tui/src/words",
    "crates/rekindle-tui/src/input/action.rs",
    "crates/rekindle-tui/src/overlay/page.rs",
    "crates/rekindle-tui/src/overlay/page/",
    "crates/rekindle-tui/src/term/caps.rs",
    "crates/rekindle-tui/src/main.rs",
];

/// Does `s` read as something said to a person?
pub(crate) fn is_sentence(s: &str) -> bool {
    let words = s
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphabetic))
        .count();
    // A format that begins with a placeholder or with padding is put
    // together from words named elsewhere.
    s.starts_with(char::is_uppercase) && words >= 2
}

pub(crate) fn check(root: &Path) -> Result<()> {
    let mut hits = Vec::new();
    let tests = crate::test_code::TestCode::load(root)?;
    for path in walk_source_files(&root.join(CRATE), &["rs"])? {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string()
            .replace('\\', "/");
        // A test file reached through a nested `#[path]` is a test all the same.
        let test = tests.is_test(&path) || rel.ends_with("_tests.rs");
        if test || TABLES.iter().any(|table| rel.starts_with(table)) {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&path) else {
            continue;
        };
        // A file that does not parse is the compiler's to report.
        let Ok(parsed) = syn::parse_file(&src) else {
            continue;
        };
        literals::for_each(&parsed, |value, token| {
            if is_sentence(value) {
                let line = literals::line_of(&src, token);
                hits.push(format!("{rel}:{line}  {token}"));
            }
        });
    }
    if hits.is_empty() {
        return Ok(());
    }
    for hit in &hits {
        println!("  ✗ {hit}");
    }
    Err(anyhow!(
        "{} sentence(s) written outside the terminal client's tables of words.\n\
         Name each in crates/rekindle-tui/src/words.rs and use the name.",
        hits.len()
    ))
}

#[cfg(test)]
#[path = "tui_sentences_tests.rs"]
mod tests;
