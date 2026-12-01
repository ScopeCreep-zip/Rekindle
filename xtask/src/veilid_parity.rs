//! Compare both lockfiles to stock Veilid and its reviewed security fixes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use toml_edit::{ArrayOfTables, DocumentMut, Item};

const UPSTREAM_LOCK: &str = "contract/veilid/upstream/v0.5.8.lock";
const UPSTREAM_COMMIT: &str = "759da70be95497cfaa2e0bb8c122b16c8cac449e";
const UPSTREAM_LOCK_SHA256: &str =
    "2ac4641266b9de6e1946037c7bda6f6487981eafa68eb2d1ec6666c1c1760aaa";
const PROJECT_LOCKS: [&str; 2] = ["Cargo.lock", "contract/veilid/Cargo.lock"];
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";
const VEILID_CRATES: [&str; 3] = ["veilid-core", "veilid-core-optimized", "veilid-tools"];

// These are verified upstream crate releases. The original stock choices
// are disallowed for these names, including when another copy is present.
// Review when the Veilid release lock changes.
const SECURITY_PINS: [(&str, &str); 10] = [
    ("async-executor", "1.14.1"),  // Yanked 1.14.0 could use a freed waker.
    ("chacha20", "0.10.2"),        // Upstream SSE2 fix and unyanked release.
    ("clipboard-win", "5.4.3"),    // Stock 5.4.1 is yanked.
    ("ctutils", "0.4.8"),          // RUSTSEC-2026-0385.
    ("curve25519-dalek", "5.1.0"), // RUSTSEC-2026-0620.
    ("form_urlencoded", "1.2.3"),  // Required by the patched url release.
    ("rustls", "0.23.46"),         // RUSTSEC-2026-0285, -0346, -0348, -0349.
    ("rustls-webpki", "0.103.17"), // RUSTSEC-2026-0382.
    ("url", "2.5.9"),              // RUSTSEC-2026-0592.
    ("webpki-roots", "1.0.12"),    // RUSTSEC-2026-0381.
];

type Versions = BTreeMap<String, BTreeSet<String>>;

pub(crate) fn check(root: &Path) -> Result<()> {
    let upstream = read_upstream_lock(root)?;
    let mut expected = versions(packages(&upstream)?)?;
    replace_stock_pins(&mut expected, &SECURITY_PINS)?;
    check_locks(root, &expected).with_context(|| format!("against Veilid commit {UPSTREAM_COMMIT}"))
}

fn read_upstream_lock(root: &Path) -> Result<DocumentMut> {
    let path = root.join(UPSTREAM_LOCK);
    let contents =
        std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    let digest = format!("{:x}", Sha256::digest(contents.as_bytes()));
    ensure!(
        digest == UPSTREAM_LOCK_SHA256,
        "{} does not match the verified lock at Veilid commit {UPSTREAM_COMMIT}",
        path.display()
    );
    contents
        .parse()
        .with_context(|| format!("parse {}", path.display()))
}

fn replace_stock_pins(expected: &mut Versions, pins: &[(&str, &str)]) -> Result<()> {
    for &(name, version) in pins {
        let stock_versions = expected.get_mut(name).with_context(|| {
            format!("reviewed security pin {name} is absent from the stock lock")
        })?;
        stock_versions.clear();
        stock_versions.insert(version.to_owned());
    }
    Ok(())
}

fn check_locks(root: &Path, expected: &Versions) -> Result<()> {
    let mut failures = 0;
    for lock in PROJECT_LOCKS {
        let document = read_lock(&root.join(lock))?;
        let packages = packages(&document)?;
        check_published_source(packages).with_context(|| format!("checking {lock}"))?;
        let project = versions(packages)?;
        for (name, actual) in project {
            let Some(expected) = expected.get(&name) else {
                continue;
            };
            let drift: Vec<_> = actual.difference(expected).map(String::as_str).collect();
            if !drift.is_empty() {
                eprintln!(
                    "{lock}: {name} has {}; Veilid dependency policy allows {}",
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
        bail!("{failures} shared packages differ from the Veilid dependency policy");
    }
    Ok(())
}

fn check_published_source(packages: &ArrayOfTables) -> Result<()> {
    for name in VEILID_CRATES {
        let mut entries = packages
            .iter()
            .filter(|entry| entry.get("name").and_then(Item::as_str) == Some(name))
            .peekable();
        ensure!(entries.peek().is_some(), "missing published {name}");
        for entry in entries {
            ensure!(
                entry.get("source").and_then(Item::as_str) == Some(CRATES_IO),
                "{name} must resolve from crates.io"
            );
        }
    }
    Ok(())
}

fn read_lock(path: &Path) -> Result<DocumentMut> {
    let contents =
        std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    contents
        .parse()
        .with_context(|| format!("parse {}", path.display()))
}

fn packages(document: &DocumentMut) -> Result<&ArrayOfTables> {
    document
        .get("package")
        .and_then(Item::as_array_of_tables)
        .context("missing package array")
}

fn versions(packages: &ArrayOfTables) -> Result<Versions> {
    let mut index = Versions::new();
    for package in packages {
        let name = package
            .get("name")
            .and_then(Item::as_str)
            .context("lock package is missing its name")?;
        let version = package
            .get("version")
            .and_then(Item::as_str)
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
