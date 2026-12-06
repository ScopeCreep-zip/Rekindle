//! `check-known-intermittent`: the real-app suite's registry of known failures
//! (`e2e/app/known-intermittent.json`, plan E7.14 "Proof-run protocol" (4))
//! cannot rot. Every entry names a spec file that exists under
//! `e2e/app/specs/`, a case title that spec declares (`it("…")`; where the
//! title is a template, the entry fills each `${…}` with the value it failed
//! with, such as a pack's name, or `*` for any), an owner (the plan step or
//! branch that owns the fix), a cause, a signature and a platform; ids are
//! unique. proof-run.ts reports a failure
//! an entry matches as known and does not rerun it, so an entry for a case
//! that no longer exists, or with no one owning its fix, would hide nothing
//! and track nothing.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde_json::Value;

const REGISTRY: &str = "e2e/app/known-intermittent.json";
const SPECS: &str = "e2e/app/specs";
const TEXT_FIELDS: &[&str] = &["id", "spec", "test", "signature", "cause", "owner", "rate"];
const PLATFORMS: &[&str] = &["linux", "darwin", "both"];

pub fn check_known_intermittent(root: &Path) -> Result<()> {
    let path = root.join(REGISTRY);
    let text = std::fs::read_to_string(&path).with_context(|| format!("read {REGISTRY}"))?;
    let doc: Value = serde_json::from_str(&text).with_context(|| format!("parse {REGISTRY}"))?;
    let Some(entries) = doc.get("entries").and_then(Value::as_array) else {
        bail!("{REGISTRY}: no \"entries\" list");
    };
    let mut problems = Vec::new();
    let mut ids = HashSet::new();
    for (i, entry) in entries.iter().enumerate() {
        problems.extend(entry_problems(root, i, entry, &mut ids));
    }
    if problems.is_empty() {
        println!(
            "check-known-intermittent: {} entries name real specs, cases and owners",
            entries.len()
        );
        return Ok(());
    }
    for p in &problems {
        eprintln!("{REGISTRY}: {p}");
    }
    bail!("check-known-intermittent: {} problem(s)", problems.len());
}

fn entry_problems(root: &Path, i: usize, entry: &Value, ids: &mut HashSet<String>) -> Vec<String> {
    let text = |field: &str| {
        entry
            .get(field)
            .and_then(Value::as_str)
            .map_or("", str::trim)
    };
    let name = if text("id").is_empty() {
        format!("entry {i}")
    } else {
        text("id").to_owned()
    };
    let mut problems: Vec<String> = TEXT_FIELDS
        .iter()
        .filter(|field| text(field).is_empty())
        .map(|field| format!("{name}: no {field}"))
        .collect();
    for field in ["cascade", "confirmed"] {
        if !entry.get(field).is_some_and(Value::is_boolean) {
            problems.push(format!("{name}: {field} must be true or false"));
        }
    }
    if !PLATFORMS.contains(&text("platform")) {
        problems.push(format!("{name}: platform must be one of {PLATFORMS:?}"));
    }
    if !text("id").is_empty() && !ids.insert(text("id").to_owned()) {
        problems.push(format!("{name}: id used twice"));
    }
    let spec = text("spec");
    if spec.is_empty() {
        return problems;
    }
    let file = root.join(SPECS).join(spec);
    let Ok(source) = std::fs::read_to_string(&file) else {
        problems.push(format!("{name}: no spec file {SPECS}/{spec}"));
        return problems;
    };
    let test = text("test");
    let titles = case_titles(&source);
    if !test.is_empty() && !titles.iter().any(|title| title_names(title, test)) {
        problems.push(format!("{name}: {spec} declares no case titled {test:?}"));
    }
    problems
}

/// A case title as the spec declares it: literal text, with each `${…}` of a
/// template literal kept as one `Hole`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Text(String),
    Hole,
}

/// The first argument of every `it(` in `source`, when it is a string or
/// template literal.
pub(crate) fn case_titles(source: &str) -> Vec<Vec<Part>> {
    let bytes = source.as_bytes();
    let mut titles = Vec::new();
    let mut at = 0;
    while let Some(found) = source[at..].find("it(") {
        let start = at + found;
        at = start + 3;
        let word_start = start == 0
            || !(bytes[start - 1].is_ascii_alphanumeric()
                || bytes[start - 1] == b'_'
                || bytes[start - 1] == b'.');
        if !word_start {
            continue;
        }
        let rest = source[at..].trim_start();
        if let Some(title) = literal(rest) {
            titles.push(title);
        }
    }
    titles
}

/// The string or template literal `s` starts with, unescaped.
fn literal(s: &str) -> Option<Vec<Part>> {
    let mut chars = s.chars();
    let quote = chars.next().filter(|q| matches!(q, '"' | '\'' | '`'))?;
    let mut parts = Vec::new();
    let mut text = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                'n' => text.push('\n'),
                't' => text.push('\t'),
                other => text.push(other),
            },
            '$' if quote == '`' && chars.clone().next() == Some('{') => {
                chars.next();
                let mut depth = 1;
                for inner in chars.by_ref() {
                    match inner {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                }
                if !text.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut text)));
                }
                parts.push(Part::Hole);
            }
            c if c == quote => {
                if !text.is_empty() {
                    parts.push(Part::Text(text));
                }
                return Some(parts);
            }
            c => text.push(c),
        }
    }
    None
}

/// Whether the registry's `test` names `title`: the title's text is the
/// same, and each `${…}` hole is filled with some text, either the value the
/// failing case had (`total-chaos`, an entry for one pack) or `*` (any).
pub(crate) fn title_names(title: &[Part], test: &str) -> bool {
    match title.split_first() {
        None => test.is_empty(),
        Some((Part::Text(t), rest)) => test
            .strip_prefix(t.as_str())
            .is_some_and(|after| title_names(rest, after)),
        Some((Part::Hole, rest)) => test
            .char_indices()
            .skip(1)
            .map(|(i, _)| i)
            .chain(std::iter::once(test.len()))
            .any(|i| i > 0 && title_names(rest, &test[i..])),
    }
}

#[cfg(test)]
#[path = "known_intermittent_tests.rs"]
mod tests;
