//! Resolve declared registry dependencies and check the Tauri release line.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{ensure, Context, Result};
use semver::{Version, VersionReq};
use serde::Deserialize;

use crate::veilid_parity::Lock;

const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    manifest_path: PathBuf,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    req: VersionReq,
    source: Option<String>,
}

#[derive(Deserialize)]
struct NpmManifest {
    dependencies: BTreeMap<String, String>,
    #[serde(rename = "devDependencies")]
    dev_dependencies: BTreeMap<String, String>,
}

type Declarations = BTreeMap<(String, Version), BTreeSet<String>>;

pub(crate) fn check_tauri(root: &Path) -> Result<()> {
    let crates = rust_declarations(root)?;
    let npm: NpmManifest = serde_json::from_slice(&std::fs::read(root.join("package.json"))?)?;
    let mut packages = Declarations::new();
    for (name, req) in npm.dependencies.into_iter().chain(npm.dev_dependencies) {
        let version = Version::parse(req.trim_start_matches(['^', '~', '=']))
            .with_context(|| format!("package.json: {name} needs a full version floor"))?;
        packages.insert((name, version), BTreeSet::from(["package.json".into()]));
    }

    check_tauri_versions(&crates, &packages)
}

fn check_tauri_versions(rust: &Declarations, npm: &Declarations) -> Result<()> {
    let tauri = rust
        .keys()
        .find_map(|(name, version)| (name == "tauri").then_some(version))
        .context("missing the Rust Tauri declaration")?;
    for package in ["@tauri-apps/api", "@tauri-apps/cli"] {
        let js = npm
            .keys()
            .find_map(|(name, version)| (name == package).then_some(version))
            .with_context(|| format!("missing {package} in package.json"))?;
        ensure!(
            (js.major, js.minor) == (tauri.major, tauri.minor),
            "{package} {js} must track the Rust Tauri {tauri} release line"
        );
    }
    Ok(())
}

pub(crate) fn rust_declarations(root: &Path) -> Result<Declarations> {
    let mut declared = Declarations::new();
    for workspace in [root.to_owned(), root.join("contract/veilid")] {
        read_workspace(&workspace, root, &mut declared)?;
    }
    Ok(declared)
}

fn read_workspace(workspace: &Path, root: &Path, declared: &mut Declarations) -> Result<()> {
    let output = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args([
            "metadata",
            "--offline",
            "--locked",
            "--no-deps",
            "--format-version",
            "1",
        ])
        .current_dir(workspace)
        .output()?;
    ensure!(
        output.status.success(),
        "cargo metadata in {} failed: {}",
        workspace.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Metadata = serde_json::from_slice(&output.stdout)?;
    let lock = Lock::read(&workspace.join("Cargo.lock"))?;
    for package in metadata.packages {
        let manifest = package
            .manifest_path
            .strip_prefix(root)?
            .display()
            .to_string();
        let resolved = lock.direct_dependencies(&package.name, &package.version)?;
        for dep in package
            .dependencies
            .iter()
            .filter(|dep| dep.source.as_deref() == Some(CRATES_IO))
        {
            let matching: Vec<_> = resolved
                .iter()
                .filter(|(name, version)| *name == dep.name && dep.req.matches(version))
                .collect();
            ensure!(
                !matching.is_empty(),
                "{manifest}: {} {} is missing from the lock",
                dep.name,
                dep.req
            );
            for &(name, ref version) in matching {
                declared
                    .entry((name.to_owned(), version.clone()))
                    .or_default()
                    .insert(manifest.clone());
            }
        }
    }
    Ok(())
}
