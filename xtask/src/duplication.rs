//! Duplication gates for the code the Rust gates cannot see.
//!
//! `crate::duplicate_bodies` and `crate::duplicate_constants`
//! cover Rust function bodies and `SCREAMING_CASE` constants. Three
//! classes fell outside them, and two of the three produced real
//! defects during the v2.0 migration:
//!
//! * **Duplicate type names across crates.** Two `MemberPresence`
//!   structs (one carrying `is_coordinator`, the concept v2.0 deleted)
//!   and two `PeerInfo` structs lived in the workspace at once. The body
//!   gate compares function bodies and these share none; the constant
//!   gate is keyed on constant names. Both were found by hand.
//! * **Frontend duplication.** `src/` had no duplication gate at all —
//!   dependency-cruiser checks *dependencies*, not repetition. 8,000
//!   lines of CSS and 30,000 of TypeScript were unguarded.
//! * **CSS declaration blocks.** The 600-line ceiling made
//!   `xfire-theme.css` split into 20 files; nothing then stopped the
//!   same three-property rule being written into four of them.
//!
//! The frontend gate is `crate::frontend_duplication`.
//!
//! These checks are deliberately conservative — they compare exact
//! normalised text, so a false positive means two things really are
//! byte-identical and someone should say why in an exception entry.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};

use crate::duplicate_constants::crate_of;
use crate::walk_source_files;

/// One recorded duplicate: a stable key plus the report lines.
pub struct Offender {
    pub key: String,
    pub lines: Vec<String>,
}

/// Accepted duplications, one key per line.
///
/// Same contract as `.dependency-cruiser-known-violations.json`: this is
/// a **burn-down, not an excuse**. No gate's severity was lowered to
/// create it, every entry is a real duplicate, and a duplicate that is
/// not in here fails CI. Shrink it by fixing duplicates and running
/// `cargo xtask baseline-duplication`.
const BASELINE_FILE: &str = "xtask/known-duplication.txt";

fn baseline_path(root: &Path) -> PathBuf {
    root.join(BASELINE_FILE)
}

pub fn load_baseline(root: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(baseline_path(root)).map_or_default(|t| {
        t.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect()
    })
}

/// Filter collected offenders against the baseline, print what is left,
/// and fail if anything survives.
pub fn report(label: &str, offenders: Vec<Offender>, root: &Path, hint: &str) -> Result<()> {
    let baseline = load_baseline(root);
    let fresh: Vec<Offender> = offenders
        .into_iter()
        .filter(|o| !baseline.contains(&o.key))
        .collect();
    if fresh.is_empty() {
        return Ok(());
    }
    let details = fresh
        .iter()
        .flat_map(|offender| offender.lines.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    Err(anyhow!(
        "{details}\n{} new {label} duplication(s).\n{hint}\n\
         If the duplication is deliberate, record it with \
         `cargo xtask baseline-duplication` and say why in the commit.",
        fresh.len()
    ))
}

/// Rewrite the baseline from the current tree.
pub fn write_baseline(root: &Path) -> Result<()> {
    let mut keys: BTreeSet<String> = BTreeSet::new();
    for o in crate::duplicate_bodies::collect_duplicate_bodies(root)? {
        keys.insert(o.key);
    }
    for o in collect_duplicate_types(root)? {
        keys.insert(o.key);
    }
    for o in crate::frontend_duplication::collect_frontend_duplication(root)? {
        keys.insert(o.key);
    }
    let mut out = String::from(
        "# Accepted duplications — a burn-down, not an excuse.\n\
         #\n\
         # Every line is a real duplicate that CI would otherwise fail on.\n\
         # No gate's severity was lowered to produce this file. A duplicate\n\
         # NOT listed here fails the build. Shrink the list by fixing\n\
         # duplicates, then run `cargo xtask baseline-duplication`.\n\
         #\n\
         # Prefer a written exception in xtask/src/duplication/type_exceptions.rs (or\n\
         # DUPLICATE_BODY_EXCEPTIONS in main.rs) when the duplication is\n\
         # deliberate and permanent — those carry a reason; this file does not.\n",
    );
    for k in &keys {
        out.push_str(k);
        out.push('\n');
    }
    std::fs::write(baseline_path(root), out).context("writing duplication baseline")?;
    println!("  wrote {} entries to {BASELINE_FILE}", keys.len());
    Ok(())
}

mod type_exceptions;
use type_exceptions::DUPLICATE_TYPE_EXCEPTIONS;

// ────────────────────────────────────────────────────────────────
// check-duplicate-types
// ────────────────────────────────────────────────────────────────

/// Extract `(name, line)` for every `struct` / `enum` / `type` alias
/// declared in a Rust file, skipping anything after `#[cfg(test)]`.
fn types_in(src: &str) -> Vec<(String, usize)> {
    let cut = src.find("#[cfg(test)]").unwrap_or(src.len());
    let src = &src[..cut];
    let mut out = Vec::new();

    // Only module-level declarations count. `type Err = …` inside a
    // `impl FromStr` is an associated type, not a type this crate owns,
    // and every crate with a `FromStr` impl would otherwise collide with
    // every other on the name `Err`.
    let mut depth = 0i32;

    for (idx, line) in src.lines().enumerate() {
        let t = line.trim_start();
        let at_module_level = depth == 0;
        depth += i32::try_from(line.matches('{').count()).unwrap_or(0)
            - i32::try_from(line.matches('}').count()).unwrap_or(0);
        if !at_module_level {
            continue;
        }
        // Only *declarations*: `pub struct Foo`, `enum Bar`, `type Baz =`.
        // A `pub use` re-export names the same type and must not count as
        // a second declaration — that is how a facade would be flagged.
        // `pub` only, including `pub(crate)`/`pub(super)`. A private type
        // is invisible outside its crate, so it cannot be confused with
        // another crate's — `struct CachedRoute` in transport's peer
        // registry and `struct InviteContext` in the join flow are
        // local details, not competing definitions.
        let vis = t
            .strip_prefix("pub(crate) ")
            .or_else(|| t.strip_prefix("pub(super) "))
            .or_else(|| t.strip_prefix("pub "));
        let Some(vis) = vis else { continue };
        let rest = ["struct ", "enum ", "type "]
            .iter()
            .find_map(|kw| vis.strip_prefix(kw));
        let Some(rest) = rest else { continue };

        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        // Skip single-letter generics-ish names and empty matches.
        if name.len() < 3 || !name.starts_with(char::is_uppercase) {
            continue;
        }
        // `pub type Result<T> = std::result::Result<T, ThisCrateError>`
        // is the idiomatic per-crate alias. Every crate is *supposed* to
        // have one; flagging them would train people to ignore the gate.
        if name == "Result" {
            continue;
        }
        out.push((name, idx + 1));
    }
    out
}

/// Fail when one type name is *declared* in two or more crates.
///
/// This is the gate that would have caught `MemberPresence` and
/// `PeerInfo`. Re-exports (`pub use other::Thing`) are not declarations,
/// so a façade — the correct way to share a type — stays silent.
pub fn check_duplicate_types(root: &Path) -> Result<()> {
    report(
        "type-name",
        collect_duplicate_types(root)?,
        root,
        "Two structs sharing a name and a role will drift, and no body- or \
         constant-based gate can see it: that is how a `MemberPresence` \
         carrying `is_coordinator` survived the coordinator's removal.\n\
         Move the type to a crate both can reach and re-export it — a \
         `pub use` facade is not a declaration, so it stays silent here.",
    )
}

pub fn collect_duplicate_types(root: &Path) -> Result<Vec<Offender>> {
    let tests = crate::test_code::TestCode::load(root)?;
    let mut by_name: BTreeMap<String, Vec<(String, String, usize)>> = BTreeMap::new();

    for subdir in ["crates", "src-tauri/src"] {
        for path in walk_source_files(&root.join(subdir), &["rs"])? {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            if tests.is_test(&path) {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            for (name, line) in types_in(&src) {
                by_name
                    .entry(name)
                    .or_default()
                    .push((crate_of(&rel), rel.clone(), line));
            }
        }
    }

    let mut offenders = Vec::new();
    for (name, sites) in &by_name {
        let crates: std::collections::BTreeSet<&str> =
            sites.iter().map(|(c, _, _)| c.as_str()).collect();
        if crates.len() < 2 {
            continue;
        }
        let key: Vec<String> = crates.iter().map(|c| format!("{c}::{name}")).collect();
        if DUPLICATE_TYPE_EXCEPTIONS.iter().any(|(allowed, _)| {
            allowed.len() == key.len() && allowed.iter().zip(key.iter()).all(|(a, k)| *a == k)
        }) {
            continue;
        }
        let mut lines = vec![format!("  ✗ `{name}` declared in {} crates", crates.len())];
        for (crate_name, rel, line) in sites {
            lines.push(format!("      {crate_name:28} {rel}:{line}"));
        }
        offenders.push(Offender {
            key: format!("type {}", key.join(" ")),
            lines,
        });
    }

    Ok(offenders)
}

// ────────────────────────────────────────────────────────────────
// check-workspace-lints
// ────────────────────────────────────────────────────────────────

/// Fail when a workspace member does not inherit `[workspace.lints]`.
///
/// CLAUDE.md states a zero-warnings policy backed by `deny(warnings)` in
/// the workspace lints — but that only applies to crates that opt in
/// with `[lints] workspace = true`. Eight did not, and nobody noticed
/// because the build was green: their warnings simply were not denied.
/// Among them was `rekindle-secrets`, the crate the architecture calls
/// "the **sole crate** that handles raw key material" and the sole
/// security boundary.
///
/// A policy that a new crate can skip by omission is not a policy, so
/// this closes it by construction.
pub fn check_workspace_lints(root: &Path) -> Result<()> {
    let mut offenders = Vec::new();
    let mut dirs: Vec<PathBuf> = walk_source_files(&root.join("crates"), &["toml"])?
        .into_iter()
        .filter(|p| p.file_name().is_some_and(|n| n == "Cargo.toml"))
        .collect();
    for extra in ["src-tauri/Cargo.toml", "xtask/Cargo.toml"] {
        let p = root.join(extra);
        if p.exists() {
            dirs.push(p);
        }
    }

    for manifest in dirs {
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        // `[lints]` followed (before the next section) by `workspace = true`.
        let inherits = text.split("[lints]").nth(1).is_some_and(|rest| {
            rest.split('[')
                .next()
                .is_some_and(|body| body.contains("workspace = true"))
        });
        if !inherits {
            let rel = manifest
                .strip_prefix(root)
                .unwrap_or(&manifest)
                .display()
                .to_string();
            offenders.push(rel);
        }
    }

    if offenders.is_empty() {
        return Ok(());
    }
    for o in &offenders {
        println!("  ✗ {o} does not inherit [workspace.lints]");
    }
    Err(anyhow!(
        "{} crate(s) opt out of the workspace lints.\n\
         Add:\n\
         \n    [lints]\n    workspace = true\n\n\
         `deny(warnings)` only reaches crates that ask for it, so an \
         omission here silently exempts a whole crate from the \
         zero-warnings policy.",
        offenders.len()
    ))
}
