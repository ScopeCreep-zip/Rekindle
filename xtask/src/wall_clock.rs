//! `check-wall-clock`: the node owns the time, so no other code reads it
//! (plan E2.B, ADR 0021). In non-test code this gate fails on four things.
//!
//! In every crate, the desktop shell and xtask ([`WALL_CLOCK`]):
//!
//! - `SystemTime::now`, `chrono::Utc::now`, `chrono::Local::now` — take the
//!   time from the clock you are given (`rekindle_utils::Clock`), or a `now`
//!   from the caller; a frontend takes it from the node's answers;
//! - `Uuid::now_v7` / `Uuid::new_v7` — a v7 id reads the wall clock and
//!   carries it to whoever sees the id; ids are random.
//!
//! Everywhere but where a process starts ([`PROCESS_STARTS`]):
//!
//! - `SystemClock` — a second one is a second clock. A `pub use` of it fails
//!   too, so no crate offers it under its own path or a new name.
//!
//! In the crates the network simulator runs ([`REAL_TIME`]):
//!
//! - `std::time::Instant::now` (also `Instant::now` / `time::Instant::now`
//!   when the file imports std's `Instant` or `time`) — use
//!   `tokio::time::Instant`;
//! - `std::thread::sleep` — use `tokio::time::sleep`.
//!
//! The netsim (`crates/rekindle-node/tests/netsim/`, `crates/rekindle-netsim`)
//! runs the production Host on a paused tokio clock and a seeded RNG, and
//! one seed must give one trace (`scenarios::one_seed_one_trace`), which the
//! paused runtime cannot order if code reads real time. Its crates are not a
//! hand list: they are every workspace crate that `rekindle-node` and
//! `rekindle-netsim` reach through their normal (not dev or build) path
//! dependencies, read from each `Cargo.toml`, so a new dependency of the
//! Host is covered the day it is added. [`OUTSIDE_THE_SIM`] excludes, by
//! path, the code the simulator replaces through a port, with the reason.
//!
//! In the desktop's TypeScript (`src/`): `Date.now()` and `new Date()`. A
//! window counts from the node's time (`src/ipc/node_time.ts`).
//!
//! Paths inside macro invocations (`tracing::info!`, `json!`, `select!`)
//! are read from the macro's tokens, since syn leaves them unparsed. There
//! are no inline markers. Test code (`#[cfg(test)]` modules,
//! `#[test]`/`#[tokio::test]` functions, `tests/` and the files only tests
//! load) is not scanned.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use syn::visit::Visit;

use crate::test_code::is_test_attr;
use crate::walk_source_files;

/// The crates whose dependency closure runs in the simulator.
const ROOTS: &[&str] = &["rekindle-node", "rekindle-netsim"];

/// The one file that reads the system's clock: `SystemClock` itself.
const SYSTEM_CLOCK_FILE: &str = "crates/rekindle-utils/src/time.rs";

/// `(file, the process that starts there)`: where a `SystemClock` is made.
const PROCESS_STARTS: &[(&str, &str)] = &[
    ("crates/rekindle-node/src/bin/rekindled.rs", "the daemon"),
    (
        "src-tauri/src/state/app_state.rs",
        "the desktop app, which shares it with its in-process Host",
    ),
    (
        "xtask/src/veilid_deviations.rs",
        "xtask, for today's date; it has no node",
    ),
    (
        "crates/rekindle-node/src/host/test_fixtures.rs",
        "a test's Host: it claims the test's temp root, as the daemon claims its own, and is \
         compiled only under `test` or the dev-only `test-fixtures` feature",
    ),
];

/// `(path prefix, why the simulator never runs it)`.
const OUTSIDE_THE_SIM: &[(&str, &str)] = &[
    (
        "crates/rekindle-idle/src/platform/",
        "the OS idle readers behind the IdleSource port; the netsim injects SimIdle",
    ),
    (
        "crates/rekindle-ipc/src/client.rs",
        "the frontends' Unix-socket client; the netsim calls each Host in process, never over IPC",
    ),
    (
        "crates/rekindle-ipc/src/message.rs",
        "the IPC wire envelope's time, kept only by the excluded client and server",
    ),
    (
        "crates/rekindle-skin/src/helper/",
        "the skin helper's wall-clock kill of a real child process (plan E7.7.1); the netsim imports no skins",
    ),
    (
        "crates/rekindle-ipc/src/server/",
        "the daemon's Unix-socket server and its connections; the netsim never binds a socket",
    ),
];

/// How a resolved path ends, and what to do instead.
type Rule = (&'static [&'static str], &'static str);

const FROM_THE_CLOCK: &str = "take the time from the rekindle_utils::Clock you are given";
const RANDOM_ID: &str = "mint a random id";
const ONE_CLOCK: &str = "take the clock the process started with";

/// Reads of the wall clock.
const WALL_CLOCK: &[Rule] = &[
    (&["SystemTime", "now"], FROM_THE_CLOCK),
    (&["Utc", "now"], FROM_THE_CLOCK),
    (&["Local", "now"], FROM_THE_CLOCK),
    (&["Uuid", "now_v7"], RANDOM_ID),
    (&["Uuid", "new_v7"], RANDOM_ID),
];

/// Makes another clock.
const ANOTHER_CLOCK: &[Rule] = &[
    (&["SystemClock"], ONE_CLOCK),
    (&["SystemClock", "default"], ONE_CLOCK),
];

/// Real time, which the simulator's paused runtime cannot order.
const REAL_TIME: &[Rule] = &[
    (
        &["std", "time", "Instant", "now"],
        "use tokio::time::Instant",
    ),
    (&["std", "thread", "sleep"], "use tokio::time::sleep"),
];

/// The rules for the file `rel`; `in_sim`: its crate runs in the simulator.
fn rules_for(rel: &str, in_sim: bool) -> Vec<Rule> {
    if rel == SYSTEM_CLOCK_FILE {
        return Vec::new();
    }
    let mut rules = WALL_CLOCK.to_vec();
    if !PROCESS_STARTS.iter().any(|(file, _)| rel == *file) {
        rules.extend(ANOTHER_CLOCK);
    }
    if in_sim && !OUTSIDE_THE_SIM.iter().any(|(p, _)| rel.starts_with(p)) {
        rules.extend(REAL_TIME);
    }
    rules
}

/// Every `a::b::c` path in a macro's tokens, groups included.
fn token_paths(tokens: proc_macro2::TokenStream, out: &mut Vec<Vec<String>>) {
    use proc_macro2::{Spacing, TokenTree};
    let mut current: Vec<String> = Vec::new();
    // Whether the last tokens were `::`, so the next ident extends the path.
    let mut colons = 0;
    for tree in tokens {
        match tree {
            TokenTree::Ident(ident) => {
                if colons != 2 && !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
                current.push(ident.to_string());
                colons = 0;
            }
            TokenTree::Punct(p) if p.as_char() == ':' && !current.is_empty() => {
                let joint_first = colons == 0 && p.spacing() == Spacing::Joint;
                colons = if joint_first || colons == 1 {
                    colons + 1
                } else {
                    0
                };
            }
            other => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
                colons = 0;
                if let TokenTree::Group(group) = other {
                    token_paths(group.stream(), out);
                }
            }
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
}

struct Finder<'a> {
    rel: &'a str,
    src: &'a str,
    rules: &'a [Rule],
    cursor: usize,
    /// Imported name → full path, from the file's `use` items.
    uses: BTreeMap<String, Vec<String>>,
    hits: Vec<String>,
}

struct UseCollector(BTreeMap<String, Vec<String>>);

impl<'ast> Visit<'ast> for UseCollector {
    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        crate::rust_uses::collect_uses(&item.tree, &mut Vec::new(), &mut self.0, &mut |_| {});
    }
}

impl Finder<'_> {
    fn resolve(&self, segments: &[String]) -> Vec<String> {
        match segments.split_first() {
            Some((first, rest)) => match self.uses.get(first) {
                Some(path) => path.iter().chain(rest).cloned().collect(),
                None => segments.to_vec(),
            },
            None => Vec::new(),
        }
    }

    fn hit(&mut self, needle: &str, fix: &str) {
        let line = match self.src[self.cursor..].find(needle) {
            Some(at) => {
                let abs = self.cursor + at;
                self.cursor = abs + needle.len();
                self.src[..abs].matches('\n').count() + 1
            }
            None => 0,
        };
        self.hits
            .push(format!("{}:{line}  {needle} — {fix}", self.rel));
    }
}

impl<'ast> Visit<'ast> for Finder<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if !item.attrs.iter().any(is_test_attr) {
            syn::visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if !item.attrs.iter().any(is_test_attr) {
            syn::visit::visit_item_fn(self, item);
        }
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if !item.attrs.iter().any(is_test_attr) {
            syn::visit::visit_impl_item_fn(self, item);
        }
    }

    fn visit_expr_path(&mut self, expr: &'ast syn::ExprPath) {
        let segments: Vec<String> = expr
            .path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        self.check_path(&segments);
        syn::visit::visit_expr_path(self, expr);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let mut paths = Vec::new();
        token_paths(mac.tokens.clone(), &mut paths);
        for segments in &paths {
            self.check_path(segments);
        }
        syn::visit::visit_macro(self, mac);
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        if !matches!(item.vis, syn::Visibility::Inherited) {
            let mut uses = BTreeMap::new();
            crate::rust_uses::collect_uses(&item.tree, &mut Vec::new(), &mut uses, &mut |_| {});
            for full in uses.values() {
                let ours = full.first().is_some_and(|c| c == "rekindle_utils");
                if ours && full.last().is_some_and(|name| name == "SystemClock") {
                    self.hit("SystemClock", "do not re-export the system's clock");
                }
            }
        }
    }
}

impl Finder<'_> {
    fn check_path(&mut self, segments: &[String]) {
        let full = self.resolve(segments);
        let ends = |s: &[&str]| full.len() >= s.len() && full[full.len() - s.len()..] == *s;
        let broken = self.rules.iter().find(|(end, _)| ends(end));
        if let Some((_, fix)) = broken {
            self.hit(&segments.join("::"), fix);
        }
    }
}

/// Where `src` breaks `rules`.
fn scan(rel: &str, src: &str, rules: &[Rule]) -> Vec<String> {
    // A file that does not parse is cargo's problem to report.
    let Ok(parsed) = syn::parse_file(src) else {
        return Vec::new();
    };
    let mut uses = UseCollector(BTreeMap::new());
    uses.visit_file(&parsed);
    let mut finder = Finder {
        rel,
        src,
        rules,
        cursor: 0,
        uses: uses.0,
        hits: Vec::new(),
    };
    finder.visit_file(&parsed);
    finder.hits
}

/// The workspace crates `name` depends on through normal path dependencies.
fn path_deps(root: &Path, name: &str) -> Result<Vec<String>> {
    let manifest = root.join("crates").join(name).join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest)
        .with_context(|| format!("reading {}", manifest.display()))?;
    let doc: toml_edit::DocumentMut = text.parse()?;
    let mut tables = vec![doc.get("dependencies")];
    if let Some(targets) = doc.get("target").and_then(|t| t.as_table_like()) {
        tables.extend(targets.iter().map(|(_, t)| t.get("dependencies")));
    }
    let mut deps = Vec::new();
    for table in tables
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_table_like())
    {
        for (dep, spec) in table.iter() {
            let path = spec.get("path").and_then(|p| p.as_str());
            if let Some(dir) = path.and_then(|p| p.strip_prefix("../")) {
                deps.push(dir.to_owned());
            } else if path.is_some() {
                deps.push(dep.to_owned());
            }
        }
    }
    Ok(deps)
}

/// Every workspace crate the simulator runs.
fn sim_crates(root: &Path) -> Result<BTreeSet<String>> {
    let mut seen = BTreeSet::new();
    let mut todo: Vec<String> = ROOTS.iter().map(|s| (*s).to_owned()).collect();
    while let Some(name) = todo.pop() {
        if seen.insert(name.clone()) {
            todo.extend(path_deps(root, &name)?);
        }
    }
    Ok(seen)
}

/// Every crate's source directory, and whether the simulator runs it.
fn source_dirs(root: &Path) -> Result<Vec<(PathBuf, bool)>> {
    let sim = sim_crates(root)?;
    let mut dirs = vec![
        (root.join("src-tauri/src"), false),
        (root.join("xtask/src"), false),
    ];
    let crates = root.join("crates");
    for entry in
        std::fs::read_dir(&crates).with_context(|| format!("reading {}", crates.display()))?
    {
        let dir = entry?.path();
        // `crates/vendor` holds other people's crates and is not one itself.
        if dir.join("Cargo.toml").is_file() {
            let in_sim = dir
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| sim.contains(name));
            dirs.push((dir.join("src"), in_sim));
        }
    }
    dirs.sort();
    Ok(dirs)
}

/// Where the desktop's TypeScript `src` reads the webview's clock. A line
/// that is only a comment is not a read.
fn scan_frontend(rel: &str, src: &str) -> Vec<String> {
    let is_comment = |line: &str| ["//", "/*", "*"].iter().any(|c| line.starts_with(c));
    src.lines()
        .enumerate()
        .filter(|(_, line)| !is_comment(line.trim_start()))
        .filter_map(|(at, line)| {
            let read = ["Date.now(", "new Date()"]
                .into_iter()
                .find(|read| line.contains(read))?;
            Some(format!(
                "{rel}:{}  {read} — use nodeNowMs() (src/ipc/node_time.ts), or performance.now() for how long",
                at + 1
            ))
        })
        .collect()
}

pub(crate) fn check_wall_clock(root: &Path) -> Result<()> {
    let tests = crate::test_code::TestCode::load(root)?;
    let mut hits = Vec::new();
    for path in walk_source_files(&root.join("src"), &["ts", "tsx"])? {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let src = std::fs::read_to_string(&path).with_context(|| format!("reading {rel}"))?;
        hits.extend(scan_frontend(&rel, &src));
    }
    for (dir, in_sim) in source_dirs(root)? {
        for path in walk_source_files(&dir, &["rs"])? {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            if tests.is_test(&path) {
                continue;
            }
            let src = std::fs::read_to_string(&path).with_context(|| format!("reading {rel}"))?;
            hits.extend(scan(&rel, &src, &rules_for(&rel, in_sim)));
        }
    }
    if hits.is_empty() {
        return Ok(());
    }
    for h in &hits {
        eprintln!("    {h}");
    }
    Err(anyhow!(
        "{} read(s) of the time outside the node's clock (plan E2.B)",
        hits.len()
    ))
}

#[cfg(test)]
#[path = "wall_clock_tests.rs"]
mod tests;
