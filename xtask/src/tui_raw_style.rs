//! `check-tui-raw-style`: the terminal client names no colour and draws no
//! line character of its own.
//!
//! A colour is a token and a drawn mark is a glyph with an ASCII twin, both
//! resolved in `tokens/` for the terminal at hand. A colour or a box
//! character written where it is drawn is right on one terminal and wrong
//! on the next: it skips the depth the terminal has, the contrast floors
//! and the twin. `term/` is where cells leave for the terminal and turns
//! resolved colours into escape sequences, so it names them too.
//!
//! The source is read line by line with its comments cut off: prose may
//! show a mark it describes.

use std::path::Path;

use anyhow::{anyhow, Result};

use crate::walk_source_files;

const CRATE: &str = "crates/rekindle-tui/src";

/// Where colours and marks are resolved, and where they leave.
const OWNERS: &[&str] = &[
    "crates/rekindle-tui/src/tokens/",
    "crates/rekindle-tui/src/term/",
];

/// What is wrong with a line of code, if anything.
pub(crate) fn fault(line: &str) -> Option<&'static str> {
    let code = line.split_once("//").map_or(line, |(code, _)| code);
    if code.contains("Color::") {
        return Some("a colour named outside tokens/");
    }
    // Box drawing, block elements and geometric shapes; braille.
    let drawn = |c: char| matches!(c, '\u{2500}'..='\u{25FF}' | '\u{2800}'..='\u{28FF}');
    code.chars()
        .any(drawn)
        .then_some("a drawn mark written outside tokens/")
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
        if test || OWNERS.iter().any(|owner| rel.starts_with(owner)) {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (at, line) in src.lines().enumerate() {
            if let Some(what) = fault(line) {
                hits.push(format!("{rel}:{}  {what}", at + 1));
            }
        }
    }
    if hits.is_empty() {
        return Ok(());
    }
    for hit in &hits {
        println!("  ✗ {hit}");
    }
    Err(anyhow!(
        "{} raw colour(s) or mark(s) in the terminal client.\n\
         Ask the theme for a Token, a State or a Glyph instead.",
        hits.len()
    ))
}

#[cfg(test)]
#[path = "tui_raw_style_tests.rs"]
mod tests;
