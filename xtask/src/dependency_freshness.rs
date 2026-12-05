//! Compare declared dependencies with cached registry releases.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, ensure, Context, Result};
use semver::{Version, VersionReq};
use serde::Deserialize;

use crate::veilid_parity::Lock;

const POLICY: &str = "dependency-versions.toml";
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

#[derive(Deserialize)]
struct Policy {
    crates: BTreeMap<String, String>,
    npm: BTreeMap<String, String>,
    #[serde(default)]
    hold: Vec<Hold>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hold {
    ecosystem: String,
    name: String,
    version: String,
    reason: String,
}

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

#[derive(Deserialize)]
struct IndexEntry {
    vers: Version,
    yanked: bool,
}

#[derive(Deserialize)]
struct NpmIndex {
    #[serde(rename = "dist-tags")]
    dist_tags: BTreeMap<String, Version>,
}

type Declarations = BTreeMap<(String, Version), BTreeSet<String>>;

pub(crate) fn check(root: &Path) -> Result<()> {
    let policy: Policy = toml_edit::de::from_str(&std::fs::read_to_string(root.join(POLICY))?)?;
    let crates = rust_declarations(root)?;
    let npm: NpmManifest = serde_json::from_slice(&std::fs::read(root.join("package.json"))?)?;
    let mut packages = Declarations::new();
    for (name, req) in npm.dependencies.into_iter().chain(npm.dev_dependencies) {
        let version = Version::parse(req.trim_start_matches(['^', '~', '=']))
            .with_context(|| format!("package.json: {name} needs a full version floor"))?;
        packages.insert((name, version), BTreeSet::from(["package.json".into()]));
    }

    check_tauri_versions(&crates, &packages)?;

    let indexes = cargo_indexes();
    let npm_cache = npm_cache();
    let mut failures = Vec::new();
    let mut used = BTreeSet::new();
    for (ecosystem, packages, known) in [
        ("crates", crates, &policy.crates),
        ("npm", packages, &policy.npm),
    ] {
        for ((name, version), manifests) in packages {
            let snapshot = known
                .get(&name)
                .map(|value| Version::parse(value))
                .transpose()?;
            let cached = if ecosystem == "crates" {
                crate_release(&indexes, &name)?
            } else {
                npm_release(npm_cache.as_deref(), &name)?
            };
            let Some(latest) = snapshot.into_iter().chain(cached).max() else {
                failures.push(format!(
                    "{ecosystem} {name}: no registry cache or entry in {POLICY}"
                ));
                continue;
            };
            if version >= latest {
                continue;
            }
            let hold = policy.hold.iter().position(|entry| {
                entry.ecosystem == ecosystem
                    && entry.name == name
                    && Version::parse(&entry.version).is_ok_and(|held| held == version)
                    && !entry.reason.trim().is_empty()
            });
            if let Some(index) = hold {
                used.insert(index);
            } else {
                failures.push(format!(
                    "{ecosystem} {name} {version} < {latest} ({})",
                    manifests.into_iter().collect::<Vec<_>>().join(", ")
                ));
            }
        }
    }
    for (index, hold) in policy.hold.iter().enumerate() {
        if !used.contains(&index) {
            failures.push(format!(
                "unused or invalid hold for {} {} {}",
                hold.ecosystem, hold.name, hold.version
            ));
        }
    }
    if !failures.is_empty() {
        bail!(
            "dependency freshness check failed:\n{}",
            failures.join("\n")
        );
    }
    Ok(())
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

fn cargo_indexes() -> Vec<PathBuf> {
    let home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".cargo")));
    home.and_then(|home| std::fs::read_dir(home.join("registry/index")).ok())
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("index.crates.io-")
        })
        .map(|entry| entry.path().join(".cache"))
        .collect()
}

fn cached(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

fn crate_release(indexes: &[PathBuf], name: &str) -> Result<Option<Version>> {
    let name = name.to_ascii_lowercase();
    let key = match name.len() {
        1 | 2 => format!("{}/{name}", name.len()),
        3 => format!("3/{}/{name}", &name[..1]),
        _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
    };
    let mut latest = None;
    for index in indexes {
        let path = index.join(&key);
        if let Some(bytes) = cached(&path)? {
            // Cargo's sparse cache prefixes the registry JSON records with
            // metadata and NUL-separated version keys.
            for record in bytes
                .split(|&byte| byte == 0)
                .filter(|bytes| bytes.starts_with(b"{"))
            {
                let entry: IndexEntry = serde_json::from_slice(record)
                    .with_context(|| format!("decode {}", path.display()))?;
                if !entry.yanked && entry.vers.pre.is_empty() {
                    latest = latest.into_iter().chain(Some(entry.vers)).max();
                }
            }
        }
    }
    Ok(latest)
}

fn npm_cache() -> Option<PathBuf> {
    let cache = if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
        PathBuf::from(xdg).join("pnpm")
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map_or_else(
            || std::env::home_dir().map(|home| home.join(".pnpm-cache")),
            |local| Some(PathBuf::from(local).join("pnpm-cache")),
        )?
    } else {
        let relative = if cfg!(target_os = "macos") {
            "Library/Caches/pnpm"
        } else {
            ".cache/pnpm"
        };
        std::env::home_dir()?.join(relative)
    };
    Some(cache.join("metadata-v1.3/registry.npmjs.org"))
}

fn npm_release(cache: Option<&Path>, name: &str) -> Result<Option<Version>> {
    let Some(cache) = cache else {
        return Ok(None);
    };
    let path = cache.join(format!("{name}.json"));
    let Some(bytes) = cached(&path)? else {
        return Ok(None);
    };
    let mut metadata: NpmIndex =
        serde_json::from_slice(&bytes).with_context(|| format!("decode {}", path.display()))?;
    Ok(metadata.dist_tags.remove("latest"))
}
