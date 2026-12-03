//! Enforce the published Veilid 0.5.8 lock in both Rekindle workspaces.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const REFERENCE: &str = "contract/veilid/upstream/v0.5.8.lock";
const DIGEST: &str = "e092ff9661fb46fef32ca7733affecf0f4890a72e7a207e17f5935afae5d0083";
const CORE_DIGEST: &str = "9ffd7c725d8ceba0b22a8a84d12783448c0d3ec7d4ec92d7c44f6fc089da29e8";
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";
const LOCKS: [&str; 2] = ["Cargo.lock", "contract/veilid/Cargo.lock"];
const EXCEPTIONS: &str = "contract/veilid/upstream/exceptions.toml";
const DEPENDABOT: &str = ".github/dependabot.yml";
const BEGIN: &str = "    # BEGIN veilid-parity ignores (cargo xtask gen-veilid-ignores)";
const END: &str = "    # END veilid-parity ignores";

#[derive(Deserialize)]
struct Lock {
    package: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
    #[serde(default)]
    dependencies: Vec<String>,
}

impl Package {
    fn label(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

impl Lock {
    fn resolve(&self, dep: &str) -> Result<usize> {
        let mut parts = dep.splitn(3, ' ');
        let name = parts.next().context("missing dependency name")?;
        let version = parts.next();
        let source = parts.next();
        let mut matches = self.package.iter().enumerate().filter(|(_, pkg)| {
            pkg.name == name
                && version.is_none_or(|v| pkg.version == v)
                && source.is_none_or(|s| pkg.source.as_deref() == Some(s.trim_matches(['(', ')'])))
        });
        let (index, _) = matches.next().with_context(|| format!("missing {dep}"))?;
        ensure!(matches.next().is_none(), "ambiguous dependency {dep}");
        Ok(index)
    }

    fn veilid_graph(&self) -> Result<BTreeSet<usize>> {
        let mut seen = BTreeSet::new();
        let mut pending = vec![self.resolve("veilid-core")?];
        while let Some(index) = pending.pop() {
            if seen.insert(index) {
                for dep in &self.package[index].dependencies {
                    pending.push(self.resolve(dep)?);
                }
            }
        }
        Ok(seen)
    }

    fn parents(&self) -> Result<Vec<BTreeSet<String>>> {
        let mut parents = vec![BTreeSet::new(); self.package.len()];
        for pkg in &self.package {
            for dep in &pkg.dependencies {
                parents[self.resolve(dep)?].insert(pkg.label());
            }
        }
        Ok(parents)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exceptions {
    #[serde(default)]
    extra: Vec<Exception>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exception {
    lock: String,
    package: String,
    parents: BTreeSet<String>,
    reason: String,
    review_by: String,
}

fn read(root: &Path, file: &str) -> Result<String> {
    std::fs::read_to_string(root.join(file)).with_context(|| format!("read {file}"))
}

fn parse<T: serde::de::DeserializeOwned>(contents: &str, file: &str) -> Result<T> {
    toml_edit::de::from_str(contents).with_context(|| format!("parse {file}"))
}

fn reference(root: &Path) -> Result<Lock> {
    let contents = read(root, REFERENCE)?;
    ensure!(
        hex::encode(Sha256::digest(contents.as_bytes())) == DIGEST,
        "{REFERENCE} must match the published veilid-core 0.5.8 Cargo.lock ({DIGEST})"
    );
    let mut lock: Lock = parse(&contents, REFERENCE)?;
    let core = lock.resolve("veilid-core")?;
    lock.package[core].source = Some(CRATES_IO.into());
    lock.package[core].checksum = Some(CORE_DIGEST.into());
    Ok(lock)
}

fn check_patch(root: &Path, manifest: &str, protected: &BTreeSet<String>) -> Result<()> {
    let doc: toml_edit::DocumentMut = read(root, manifest)?.parse()?;
    if let Some(sources) = doc.get("patch").and_then(toml_edit::Item::as_table) {
        for (_, source) in sources {
            if let Some(entries) = source.as_table() {
                for (alias, entry) in entries {
                    let name = entry
                        .get("package")
                        .and_then(toml_edit::Item::as_str)
                        .unwrap_or(alias);
                    ensure!(
                        !protected.contains(name),
                        "{manifest}: [patch] replaces protected {name}"
                    );
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn check(root: &Path, print_align: bool) -> Result<()> {
    let stock = reference(root)?;
    let exceptions: Exceptions = parse(&read(root, EXCEPTIONS)?, EXCEPTIONS)?;
    let mut used = BTreeSet::new();
    let mut failures = 0;
    let mut protected: BTreeSet<_> = stock.package.iter().map(|p| p.name.clone()).collect();
    let locks = project_locks(root)?;
    let active = active_names(&locks);
    for (file, project, reached) in &locks {
        let file = *file;
        let parents = project.parents()?;
        let workspace: BTreeSet<_> = project
            .package
            .iter()
            .filter(|p| p.source.is_none())
            .map(Package::label)
            .collect();
        let manifest = file.replace("Cargo.lock", "Cargo.toml");
        for name in ["veilid-core", "veilid-core-optimized", "veilid-tools"] {
            let pkg = &project.package[project.resolve(name)?];
            ensure!(
                pkg.version == "0.5.8" && reached.contains(&project.resolve(name)?),
                "{file}: expected Veilid 0.5.8 for {name}"
            );
        }
        for (index, pkg) in project.package.iter().enumerate() {
            let in_graph = reached.contains(&index);
            let expected: Vec<_> = stock
                .package
                .iter()
                .filter(|p| p.name == pkg.name)
                .collect();
            if in_graph {
                if pkg.source.as_deref() != Some(CRATES_IO) || pkg.checksum.is_none() {
                    eprintln!(
                        "{file}: {} in Veilid's graph must be from crates.io with a checksum",
                        pkg.label()
                    );
                    failures += 1;
                }
                protected.insert(pkg.name.clone());
            }
            if expected.is_empty() || !active.contains(pkg.name.as_str()) {
                continue;
            }
            if expected.iter().any(|p| {
                pkg.version == p.version && pkg.source == p.source && pkg.checksum == p.checksum
            }) {
                continue;
            }
            let direct = parents[index].iter().any(|p| workspace.contains(p));
            if !in_graph && !direct {
                if let Some((number, _)) = exceptions.extra.iter().enumerate().find(|(_, e)| {
                    e.lock == file
                        && e.package == pkg.label()
                        && e.parents == parents[index]
                        && !e.reason.trim().is_empty()
                        && !e.review_by.trim().is_empty()
                }) {
                    used.insert(number);
                    continue;
                }
            }
            let versions: Vec<_> = expected.iter().map(|p| p.version.as_str()).collect();
            eprintln!(
                "{file}: {} checksum {:?}, packaged Veilid 0.5.8 allows {versions:?}, parents {:?}",
                pkg.label(),
                pkg.checksum,
                parents[index]
            );
            if print_align && in_graph && versions.len() == 1 && pkg.version != versions[0] {
                let manifest_arg = if file == LOCKS[0] {
                    String::new()
                } else {
                    format!(" --manifest-path {manifest}")
                };
                println!(
                    "cargo update{manifest_arg} -p {}@{} --precise {}",
                    pkg.name, pkg.version, versions[0]
                );
            }
            failures += 1;
        }
        check_patch(root, &manifest, &protected)?;
    }
    for (number, entry) in exceptions.extra.iter().enumerate() {
        if !used.contains(&number) {
            eprintln!(
                "{}: unused or stale Veilid parity exception for {}",
                entry.lock, entry.package
            );
            failures += 1;
        }
    }
    ensure!(
        failures == 0,
        "{failures} Veilid dependency parity failures ({DIGEST})"
    );
    check_ignores(root, &stock, false)
}

type ProjectLock = (&'static str, Lock, BTreeSet<usize>);

fn active_names(locks: &[ProjectLock]) -> BTreeSet<&str> {
    locks
        .iter()
        .flat_map(|(_, lock, reached)| {
            reached
                .iter()
                .map(|&index| lock.package[index].name.as_str())
        })
        .collect()
}

fn project_locks(root: &Path) -> Result<Vec<ProjectLock>> {
    LOCKS
        .into_iter()
        .map(|file| {
            let project: Lock = parse(&read(root, file)?, file)?;
            let reached = project
                .veilid_graph()
                .with_context(|| format!("walk {file}"))?;
            Ok((file, project, reached))
        })
        .collect()
}

fn check_ignores(root: &Path, stock: &Lock, write: bool) -> Result<()> {
    use std::fmt::Write as _;
    let locks = project_locks(root)?;
    let packaged: BTreeSet<_> = stock.package.iter().map(|p| p.name.as_str()).collect();
    let active = active_names(&locks);
    let names: BTreeSet<_> = locks[0]
        .1
        .package
        .iter()
        .map(|p| p.name.as_str())
        .filter(|name| packaged.contains(name) && active.contains(name))
        .collect();
    let config = read(root, DEPENDABOT)?;
    let (before, rest) = config
        .split_once(BEGIN)
        .context("missing Dependabot begin marker")?;
    let (actual, after) = rest
        .split_once(END)
        .context("missing Dependabot end marker")?;
    let mut expected = String::from("\n");
    for name in names {
        writeln!(expected, "      - dependency-name: \"{name}\"")?;
    }
    if write {
        std::fs::write(
            root.join(DEPENDABOT),
            format!("{before}{BEGIN}{expected}{END}{after}"),
        )?;
    } else if actual != expected {
        bail!("stale Veilid Dependabot ignores: run cargo xtask gen-veilid-ignores");
    }
    Ok(())
}

pub(crate) fn generate_ignores(root: &Path) -> Result<()> {
    check_ignores(root, &reference(root)?, true)
}

#[cfg(test)]
#[path = "veilid_parity_tests.rs"]
mod tests;
