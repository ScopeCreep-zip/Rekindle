//! Compare both Rekindle lockfiles to the unmodified upstream lockfile.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{bail, Context, Result};
use toml_edit::DocumentMut;

const UPSTREAM_LOCK: &str = "contract/veilid/upstream/v0.5.8.lock";
const PROJECT_LOCKS: [&str; 2] = ["Cargo.lock", "contract/veilid/Cargo.lock"];

type Versions = BTreeMap<String, BTreeSet<String>>;

pub(crate) fn check(root: &Path) -> Result<()> {
    let upstream = read_versions(&root.join(UPSTREAM_LOCK))?;
    let mut failures = 0;
    for lock in PROJECT_LOCKS {
        let project = read_versions(&root.join(lock))?;
        for (name, actual) in project {
            let Some(expected) = upstream.get(&name) else {
                continue;
            };
            let drift: Vec<_> = actual.difference(expected).map(String::as_str).collect();
            if !drift.is_empty() {
                eprintln!(
                    "{lock}: {name} has {}; stock Veilid allows {}",
                    drift.join(", "),
                    expected
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                failures += 1;
            }
        }
    }
    if failures > 0 {
        bail!("{failures} shared packages differ from the stock Veilid lock");
    }
    Ok(())
}

fn read_versions(path: &Path) -> Result<Versions> {
    let contents =
        std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    parse_versions(&contents).with_context(|| format!("parse {}", path.display()))
}

fn parse_versions(contents: &str) -> Result<Versions> {
    let document = contents.parse::<DocumentMut>()?;
    let packages = document
        .get("package")
        .and_then(toml_edit::Item::as_array_of_tables)
        .context("missing package array")?;
    let mut index = Versions::new();
    for package in packages {
        let name = package
            .get("name")
            .and_then(toml_edit::Item::as_str)
            .context("lock package is missing its name")?;
        let version = package
            .get("version")
            .and_then(toml_edit::Item::as_str)
            .with_context(|| format!("lock package {name} is missing its version"))?;
        index
            .entry(name.to_owned())
            .or_default()
            .insert(version.to_owned());
    }
    Ok(index)
}

#[cfg(test)]
#[path = "veilid_parity_tests.rs"]
mod tests;
