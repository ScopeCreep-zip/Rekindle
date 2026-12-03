//! `check-e2e-parity` (plan E7.14, "E2E parity with the app"): the
//! real-app suite (`e2e/app`, `e2e/walk`) stays at parity with the app it
//! drives. The suite derives its inventories from the app's sources of
//! truth (`e2e/app/skin-pack.ts` `builtinPacks`, `e2e/app/pack-roles.ts`,
//! the frontend's `WindowKind`), and this gate fails when the two drift:
//!
//! - (a) [spec literals](crate::e2e_parity_literals): an e2e array lists
//!   two or more built-in pack ids (the `.rkskin` stems under
//!   [`BUILTIN_DIR`]) or window kinds, instead of deriving them;
//! - (b) [window kinds](crate::e2e_parity_windows): a window kind, label
//!   or route the app defines is reached by no e2e file and is not in the
//!   reviewed exemption table;
//! - (c) [dead selectors](crate::e2e_parity_selectors): a class, `data-*`
//!   attribute or `data-testid` an e2e selector names exists nowhere in
//!   `src/` or the Host's served-CSS generators;
//! - (d) [outcome rows](crate::e2e_parity_outcomes): a Host skin action
//!   has no declared outcome row in the action→outcome table, the served
//!   table omits it, or the clickables oracle does not read the table;
//! - (e) [spec drift](crate::e2e_parity_drift): an e2e file invokes a Tauri
//!   command `invoke.rs` does not register, posts to a `/wdio/` hook the
//!   WebDriver build does not route, or listens on an event channel
//!   `subscriptions.ts` does not demultiplex.
//!
//! `docs/contributor/testing.md` ("E2E parity") says how to add a pack,
//! window or action without breaking it.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{anyhow, Context, Result};

use crate::e2e_parity_lex::{tokens, Token};
use crate::import_skin::BUILTIN_DIR;
use crate::walk_source_files;

/// The real-app suite's trees.
pub(crate) const E2E_DIRS: [&str; 2] = ["e2e/app", "e2e/walk"];

/// One e2e source file, tokenized.
pub(crate) struct E2eFile {
    pub(crate) rel: String,
    pub(crate) toks: Vec<Token>,
}

impl E2eFile {
    pub(crate) fn new(rel: &str, src: &str) -> Self {
        Self {
            rel: rel.to_owned(),
            toks: tokens(src),
        }
    }
}

fn rel_of(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
        .replace('\\', "/")
}

fn read(root: &Path, rel: &str) -> Result<String> {
    std::fs::read_to_string(root.join(rel)).with_context(|| format!("reading {rel}"))
}

/// Every TypeScript file of the suite, sorted.
fn e2e_files(root: &Path) -> Result<Vec<E2eFile>> {
    let mut out = Vec::new();
    for dir in E2E_DIRS {
        for path in walk_source_files(&root.join(dir), &["ts"])? {
            let rel = rel_of(root, &path);
            let src = read(root, &rel)?;
            out.push(E2eFile::new(&rel, &src));
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

/// The built-in pack ids: each `.rkskin` stem under [`BUILTIN_DIR`], the
/// directory `cargo xtask import-builtins` writes.
fn pack_ids(root: &Path) -> Result<BTreeSet<String>> {
    let dir = root.join(BUILTIN_DIR);
    let mut out = BTreeSet::new();
    for entry in std::fs::read_dir(&dir).with_context(|| format!("reading {BUILTIN_DIR}"))? {
        let path = entry?.path();
        if path.extension().is_some_and(|x| x == "rkskin") {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                out.insert(stem.to_owned());
            }
        }
    }
    if out.is_empty() {
        return Err(anyhow!("{BUILTIN_DIR} holds no .rkskin package"));
    }
    Ok(out)
}

/// The text the app's selectors can come from: every file under `src/`
/// (TS, TSX, CSS, HTML) and the Host's served-CSS and tree generators.
pub(crate) const SELECTOR_SOURCES: [(&str, &[&str]); 4] = [
    ("src", &["ts", "tsx", "css"]),
    ("crates/rekindle-skin/src", &["rs"]),
    ("crates/rekindle-types/src/dto", &["rs"]),
    ("index.html", &[]),
];

fn selector_corpus(root: &Path) -> Result<String> {
    let mut corpus = String::new();
    for (dir, exts) in SELECTOR_SOURCES {
        let path = root.join(dir);
        if path.is_file() {
            corpus.push_str(&read(root, dir)?);
            corpus.push('\n');
            continue;
        }
        for file in walk_source_files(&path, exts)? {
            corpus.push_str(&read(root, &rel_of(root, &file))?);
            corpus.push('\n');
        }
    }
    Ok(corpus)
}

/// Print each hit and fail with `what` when there are any.
pub(crate) fn report(rule: &str, hits: &[String]) -> Result<()> {
    if hits.is_empty() {
        return Ok(());
    }
    for h in hits {
        println!("  ✗ ({rule}) {h}");
    }
    Err(anyhow!("{} {rule} violation(s)", hits.len()))
}

pub(crate) fn check_e2e_parity(root: &Path) -> Result<()> {
    let files = e2e_files(root)?;
    let windows = crate::e2e_parity_windows::Inventory::load(root)?;
    let mut failed = Vec::new();

    let packs = pack_ids(root)?;
    let kinds = windows.literal_kinds();
    let literals = crate::e2e_parity_literals::scan(&files, &packs, &kinds);
    let unreached = windows.unreached(&files);
    let corpus = selector_corpus(root)?;
    let dead = crate::e2e_parity_selectors::dead(&files, &corpus);
    let outcomes = crate::e2e_parity_outcomes::check(root)?;
    let drift = crate::e2e_parity_drift::Registry::load(root)?.drift(&files);
    for (rule, hits) in [
        ("spec-literal", literals),
        ("window-kind", unreached),
        ("dead-selector", dead),
        ("outcome-row", outcomes),
        ("spec-drift", drift),
    ] {
        if let Err(err) = report(rule, &hits) {
            failed.push(err.to_string());
        }
    }
    if failed.is_empty() {
        return Ok(());
    }
    Err(anyhow!(
        "{} (docs/contributor/testing.md \"E2E parity\")",
        failed.join("; ")
    ))
}
