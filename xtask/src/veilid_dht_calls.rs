//! `check-veilid-dht-calls`: every Veilid DHT and private-route call has
//! one owner (plan C7.11).
//!
//! - App routing contexts come from the shared explicit safety constructor.
//!   The Veilid default is reserved for its internal route pool.
//! - DHT record calls (`open_dht_record`, `get_dht_value`, …) run only in
//!   the record pool's Veilid backend, `rekindle-protocol/src/dht/backend.rs`
//!   (plan E2.B): the pool calls it through `rekindle_records::port::
//!   DhtBackend`, and holds each record's lease, writer and watch,
//!   serializes per subkey, and never aborts a call mid-commit (plans
//!   C7.3–C7.6).
//! - `import_remote_private_route` runs only in the process's one importer,
//!   `dht/route_imports.rs` (plan C7.2): a second importer's release drops
//!   the shared import for every sender.
//! - Our own private routes are allocated and released only by their
//!   owners: `own_routes.rs` (general and media, plan C7.9) and the relay
//!   feature's dedicated routes (`services/relay/offer.rs`, plan C7.9f). A
//!   remote route is never released: Veilid releases a dead one itself
//!   (`ping_validator.rs:610-628`, plan C7.9e).
//!
//! - `rekindle-transport` and `rekindle-records` name no `veilid_core` at
//!   all, in code, comments or manifest (plan C9.1): the transport runs on
//!   the Veilid-free ports of `rekindle_records::port`, which only
//!   `rekindle-protocol` implements over Veilid.
//!
//! Only crates that depend on `veilid-core` can make these calls, so only
//! they are scanned: a deps trait in a Veilid-free crate may reuse a method
//! name (`get_dht_value` on governance-runtime's overflow seam) without
//! being a Veilid call.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use syn::visit::Visit;

use crate::walk_source_files;

/// A Veilid method and the source paths (relative to the workspace root,
/// prefix match) allowed to call it.
struct Rule {
    methods: &'static [&'static str],
    owners: &'static [&'static str],
    why: &'static str,
}

const RULES: &[Rule] = &[
    Rule {
        methods: &["routing_context", "with_safety"],
        owners: &["crates/rekindle-protocol/src/dht/backend.rs"],
        why: "app routing contexts use the shared explicit safety selection",
    },
    Rule {
        methods: &["with_default_safety"],
        owners: &[],
        why: "app traffic must never switch to Veilid's default safety",
    },
    Rule {
        methods: &[
            "create_dht_record",
            "open_dht_record",
            "close_dht_record",
            "delete_dht_record",
            "get_dht_value",
            "set_dht_value",
            "inspect_dht_record",
            "watch_dht_values",
            "cancel_dht_watch",
            "transact_dht_records",
        ],
        owners: &["crates/rekindle-protocol/src/dht/backend.rs"],
        why: "DHT calls go through the record pool's backend (rekindle_protocol::dht::backend)",
    },
    Rule {
        methods: &["import_remote_private_route"],
        owners: &["crates/rekindle-protocol/src/dht/route_imports.rs"],
        why: "peer routes are imported only by RouteImports",
    },
    Rule {
        methods: &["new_private_route"],
        owners: &[],
        why: "Rekindle receive routes require an explicit hop depth",
    },
    Rule {
        methods: &["new_custom_private_route", "release_private_route"],
        owners: &[
            "crates/rekindle-protocol/src/own_routes.rs",
            "src-tauri/src/services/relay/offer.rs",
        ],
        why:
            "own routes are allocated and released only by VeilidRouteAllocator or the relay offer",
    },
];

struct Finder<'a> {
    rel: &'a str,
    src: &'a str,
    /// Byte offset past the previous hit's text, so repeated occurrences
    /// report their own lines (no `span-locations` on proc-macro2).
    cursor: usize,
    hits: Vec<String>,
}

impl Finder<'_> {
    fn hit(&mut self, method: &str, why: &str) {
        let needle = format!(".{method}(");
        let line = match self.src[self.cursor..].find(&needle) {
            Some(at) => {
                let abs = self.cursor + at;
                self.cursor = abs + needle.len();
                self.src[..abs].matches('\n').count() + 1
            }
            None => 0,
        };
        self.hits
            .push(format!("{}:{line}  .{method}(…) — {why}", self.rel));
    }
}

impl<'ast> Visit<'ast> for Finder<'_> {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let name = call.method.to_string();
        for rule in RULES {
            if rule.methods.contains(&name.as_str())
                && !rule.owners.iter().any(|owner| self.rel.starts_with(owner))
            {
                self.hit(&name, rule.why);
            }
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

fn scan(rel: &str, src: &str) -> Vec<String> {
    // A file that does not parse is cargo's problem to report.
    let Ok(parsed) = syn::parse_file(src) else {
        return Vec::new();
    };
    let mut finder = Finder {
        rel,
        src,
        cursor: 0,
        hits: Vec::new(),
    };
    finder.visit_file(&parsed);
    finder.hits
}

/// The source directories of every workspace package that depends on
/// `veilid-core`.
fn veilid_linked_sources(root: &Path) -> Result<Vec<PathBuf>> {
    let mut manifests: Vec<PathBuf> = std::fs::read_dir(root.join("crates"))?
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("Cargo.toml"))
        .collect();
    manifests.push(root.join("src-tauri/Cargo.toml"));
    let mut dirs = Vec::new();
    for manifest in manifests {
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        let doc: toml_edit::DocumentMut = text.parse()?;
        let depends = ["dependencies", "dev-dependencies"]
            .iter()
            .any(|table| doc.get(table).and_then(|t| t.get("veilid-core")).is_some());
        if depends {
            if let Some(dir) = manifest.parent() {
                dirs.push(dir.join("src"));
            }
        }
    }
    dirs.sort();
    Ok(dirs)
}

/// The crates that run on the ports and must name no Veilid type (plan
/// C9.1).
const VEILID_FREE: &[&str] = &[
    "rekindle-transport",
    "rekindle-records",
    "rekindle-record-pool",
    "rekindle-netsim",
];

/// Every mention of `veilid_core` (or a `veilid-core` dependency) in a
/// [`VEILID_FREE`] crate.
fn veilid_free_hits(root: &Path) -> Result<Vec<String>> {
    let mut hits = Vec::new();
    for name in VEILID_FREE {
        let dir = root.join("crates").join(name);
        let manifest = dir.join("Cargo.toml");
        if let Ok(text) = std::fs::read_to_string(&manifest) {
            let doc: toml_edit::DocumentMut = text.parse()?;
            for table in ["dependencies", "dev-dependencies"] {
                if doc.get(table).and_then(|t| t.get("veilid-core")).is_some() {
                    hits.push(format!(
                        "crates/{name}/Cargo.toml  [{table}] veilid-core — {name} runs on the ports (plan C9.1)"
                    ));
                }
            }
        }
        for path in walk_source_files(&dir.join("src"), &["rs"])? {
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            hits.extend(names_veilid_core(&rel, &src));
        }
    }
    Ok(hits)
}

fn names_veilid_core(rel: &str, src: &str) -> Vec<String> {
    src.lines()
        .enumerate()
        .filter(|(_, line)| line.contains("veilid_core"))
        .map(|(i, _)| {
            format!(
                "{rel}:{}  veilid_core — this crate runs on the ports (plan C9.1)",
                i + 1
            )
        })
        .collect()
}

// Previously used as application retry predicates. Guard against these
// literals coming back after each diagnostic has moved to a typed branch.
const ROUTE_ERROR_TEXT: &[&str] = &[
    "could not get remote private route",
    "route key does not exist",
    "route id does not exist",
    "safety route not in cache",
    "safety route id missing, try again later",
    r#""Not attached""#,
];

fn route_error_text_hits(rel: &str, src: &str) -> Vec<String> {
    if rel
        .split('/')
        .any(|part| part == "tests" || part == "tests.rs" || part.ends_with("_tests.rs"))
    {
        return Vec::new();
    }
    src.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .filter(|(_, line)| ROUTE_ERROR_TEXT.iter().any(|text| line.contains(text)))
        .map(|(line, _)| {
            format!(
                "{rel}:{}  use the Veilid error variant instead of diagnostic text",
                line + 1
            )
        })
        .collect()
}

fn route_error_text_in_workspace(root: &Path) -> Result<Vec<String>> {
    let mut hits = Vec::new();
    for dir in ["crates", "src-tauri/src"] {
        for path in walk_source_files(&root.join(dir), &["rs"])? {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            let source = std::fs::read_to_string(&path)?;
            hits.extend(route_error_text_hits(&rel, &source));
        }
    }
    Ok(hits)
}

pub(crate) fn check_veilid_dht_calls(root: &Path) -> Result<()> {
    let mut hits = veilid_free_hits(root)?;
    hits.extend(route_error_text_in_workspace(root)?);
    for dir in veilid_linked_sources(root)? {
        for path in walk_source_files(&dir, &["rs"])? {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            hits.extend(scan(&rel, &src));
        }
    }
    if hits.is_empty() {
        return Ok(());
    }
    for h in &hits {
        println!("  ✗ {h}");
    }
    Err(anyhow!(
        "{} Veilid DHT/route call(s) outside their owner, Veilid in a port crate, or a legacy route error literal.",
        hits.len()
    ))
}

#[cfg(test)]
#[path = "veilid_dht_calls_tests.rs"]
mod tests;
