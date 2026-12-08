//! Enforce the published Veilid 0.5.8 lock in both Rekindle workspaces.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::veilid_deviations::{self, Deviations};

const REFERENCE: &str = "contract/veilid/upstream/v0.5.8.lock";
const DIGEST: &str = "e092ff9661fb46fef32ca7733affecf0f4890a72e7a207e17f5935afae5d0083";
const CORE_DIGEST: &str = "9ffd7c725d8ceba0b22a8a84d12783448c0d3ec7d4ec92d7c44f6fc089da29e8";
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";
const LOCKS: [&str; 2] = ["Cargo.lock", "contract/veilid/Cargo.lock"];
const DEPENDABOT: &str = ".github/dependabot.yml";
const BEGIN: &str = "    # BEGIN veilid-parity ignores (cargo xtask gen-veilid-ignores)";
const END: &str = "    # END veilid-parity ignores";

#[derive(Deserialize)]
pub(crate) struct Lock {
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
    pub(crate) fn read(path: &Path) -> Result<Self> {
        parse(&std::fs::read_to_string(path)?, &path.display().to_string())
    }

    pub(crate) fn direct_dependencies(
        &self,
        name: &str,
        version: &str,
    ) -> Result<Vec<(&str, semver::Version)>> {
        let package = self
            .package
            .iter()
            .find(|pkg| pkg.name == name && pkg.version == version && pkg.source.is_none())
            .with_context(|| format!("missing local package {name} {version}"))?;
        package
            .dependencies
            .iter()
            .map(|dep| {
                let resolved = &self.package[self.resolve(dep)?];
                Ok((
                    resolved.name.as_str(),
                    semver::Version::parse(&resolved.version)?,
                ))
            })
            .collect()
    }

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

    fn versions(&self, name: &str) -> Vec<semver::Version> {
        self.package
            .iter()
            .filter(|pkg| pkg.name == name)
            .filter_map(|pkg| semver::Version::parse(&pkg.version).ok())
            .collect()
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

/// Follow the packaged edges enabled in the project lock. Cargo records a
/// union of feature edges, so an edge enabled only by another workspace
/// dependency (or by mock-api) has no packaged version to compare.
fn compare_graph(
    file: &str,
    stock: &Lock,
    project: &Lock,
    deviations: &Deviations,
    print_align: bool,
) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut used = BTreeSet::new();
    let mut pending = vec![(
        stock.resolve("veilid-core")?,
        project.resolve("veilid-core")?,
    )];
    let mut failures = 0;
    while let Some((expected_id, actual_id)) = pending.pop() {
        if !seen.insert((expected_id, actual_id)) {
            continue;
        }
        let expected = &stock.package[expected_id];
        let actual = &project.package[actual_id];
        let deviation = (actual.source == expected.source)
            .then(|| deviations.find(&actual.name, &expected.version, &actual.version))
            .flatten();
        if let Some(index) = deviation {
            used.insert(index);
        } else if actual.version != expected.version
            || actual.source != expected.source
            || actual.checksum != expected.checksum
        {
            eprintln!(
                "{file}: {} does not match packaged {} (source {:?}, checksum {:?})",
                actual.label(),
                expected.label(),
                expected.source,
                expected.checksum
            );
            if print_align && actual.version != expected.version {
                let manifest_arg = if file == LOCKS[0] {
                    String::new()
                } else {
                    format!(
                        " --manifest-path {}",
                        file.replace("Cargo.lock", "Cargo.toml")
                    )
                };
                println!(
                    "cargo update{manifest_arg} -p {}@{} --precise {}",
                    actual.name, actual.version, expected.version
                );
            }
            failures += 1;
        }
        for dep in &actual.dependencies {
            let actual_dep = project.resolve(dep)?;
            let actual_pkg = &project.package[actual_dep];
            let mut candidates = expected
                .dependencies
                .iter()
                .map(|dep| stock.resolve(dep))
                .collect::<Result<Vec<_>>>()?;
            candidates.retain(|&dep| stock.package[dep].name == actual_pkg.name);
            if let Some(expected_dep) = candidates
                .iter()
                .find(|&&id| stock.package[id].version == actual_pkg.version)
                .or_else(|| candidates.first())
            {
                pending.push((*expected_dep, actual_dep));
            }
        }
    }
    failures += deviations.unused(file, &used);
    ensure!(
        failures == 0,
        "{failures} Veilid dependency parity failures ({DIGEST})"
    );
    Ok(())
}

/// The recorded security deviations, validated against `stock` today.
fn deviations(root: &Path, stock: &Lock) -> Result<Deviations> {
    Deviations::load(
        root,
        &|name| stock.versions(name),
        veilid_deviations::today(),
    )
}

pub(crate) fn check(root: &Path, print_align: bool) -> Result<()> {
    let stock = reference(root)?;
    let deviations = deviations(root, &stock)?;
    let mut failures = 0;
    for file in LOCKS {
        let project = parse(&read(root, file)?, file)?;
        if let Err(error) = compare_graph(file, &stock, &project, &deviations, print_align) {
            eprintln!("{file}: {error:#}");
            failures += 1;
        }
    }
    ensure!(
        failures == 0,
        "Veilid parity failed in {failures} lockfile(s)"
    );
    Ok(())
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

/// The first release outside `version`'s Cargo-compatible line, or `None` for
/// a `0.0.z` release, whose line holds that release alone.
fn next_line(version: &semver::Version) -> Option<semver::Version> {
    match (version.major, version.minor) {
        (0, 0) => None,
        (0, minor) => Some(semver::Version::new(0, minor + 1, 0)),
        (major, _) => Some(semver::Version::new(major + 1, 0, 0)),
    }
}

/// One Dependabot ignore: a dependency only Veilid's graph reaches is ignored
/// outright; a dependency Rekindle also declares keeps its major updates and
/// loses only the releases above the version Veilid's graph resolves to in its
/// compatible line (a recorded deviation's resolved version included).
enum Ignore<'a> {
    All(&'a str),
    Above(&'a str, BTreeSet<semver::Version>),
}

fn render(ignores: &[Ignore<'_>]) -> Result<String> {
    use std::fmt::Write as _;
    let mut block = String::from("\n");
    for ignore in ignores {
        match ignore {
            Ignore::All(name) => writeln!(block, "      - dependency-name: \"{name}\"")?,
            Ignore::Above(name, versions) => {
                let ranges: Vec<_> = versions
                    .iter()
                    .filter_map(|v| next_line(v).map(|end| format!("\">{v}, <{end}\"")))
                    .collect();
                if !ranges.is_empty() {
                    writeln!(block, "      - dependency-name: \"{name}\"")?;
                    writeln!(block, "        versions: [{}]", ranges.join(", "))?;
                }
            }
        }
    }
    Ok(block)
}

/// The generated block between the markers, from the root lock (the one
/// Dependabot updates) and both workspaces' declarations.
fn expected_ignores(root: &Path, stock: &Lock) -> Result<String> {
    let locks = project_locks(root)?;
    let packaged: BTreeSet<_> = stock.package.iter().map(|p| p.name.as_str()).collect();
    let active = active_names(&locks);
    let declared = crate::dependency_freshness::rust_declarations(root)?;
    let direct: BTreeSet<_> = declared.keys().map(|(name, _)| name.as_str()).collect();
    let (_, lock, reached) = &locks[0];
    let names: BTreeSet<_> = lock
        .package
        .iter()
        .map(|p| p.name.as_str())
        .filter(|name| packaged.contains(name) && active.contains(name))
        .collect();
    let ignores: Vec<_> = names
        .into_iter()
        .map(|name| {
            if !direct.contains(name) {
                return Ok(Ignore::All(name));
            }
            let versions = reached
                .iter()
                .map(|&index| &lock.package[index])
                .filter(|pkg| pkg.name == name)
                .map(|pkg| semver::Version::parse(&pkg.version))
                .collect::<Result<_, _>>()?;
            Ok(Ignore::Above(name, versions))
        })
        .collect::<Result<_>>()?;
    render(&ignores)
}

fn split_ignores(config: &str) -> Result<(&str, &str, &str)> {
    let (before, rest) = config
        .split_once(BEGIN)
        .context("missing Dependabot begin marker")?;
    let (block, after) = rest
        .split_once(END)
        .context("missing Dependabot end marker")?;
    Ok((before, block, after))
}

pub(crate) fn generate_ignores(root: &Path) -> Result<()> {
    let expected = expected_ignores(root, &reference(root)?)?;
    let config = read(root, DEPENDABOT)?;
    let (before, _, after) = split_ignores(&config)?;
    std::fs::write(
        root.join(DEPENDABOT),
        format!("{before}{BEGIN}{expected}{END}{after}"),
    )?;
    Ok(())
}

/// Fail when the Dependabot block differs from what the locks generate.
pub(crate) fn check_ignores(root: &Path) -> Result<()> {
    let expected = expected_ignores(root, &reference(root)?)?;
    compare_ignores(&read(root, DEPENDABOT)?, &expected)
}

fn compare_ignores(config: &str, expected: &str) -> Result<()> {
    let (_, block, _) = split_ignores(config)?;
    ensure!(
        block == expected,
        "{DEPENDABOT}: the veilid-parity ignores are stale; run `cargo xtask gen-veilid-ignores`"
    );
    Ok(())
}

#[cfg(test)]
#[path = "veilid_parity_tests.rs"]
mod tests;
