//! Source provenance embedded independently of protocol compatibility.

use std::path::Path;
use std::process::Command;

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("TZ", "UTC")
        .output()
        .expect("git must be available when building a Git checkout");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("Git metadata is UTF-8")
        .trim_end()
        .to_owned()
}

pub fn emit(manifest: &Path) {
    let root = manifest
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    println!("cargo:rerun-if-changed=build_identity.rs");
    let (commit, committed, state, release) = if root.join(".git").exists() {
        let watch_git = |name: &str| {
            let path = root.join(git(root, &["rev-parse", "--git-path", name]));
            // Cargo runs the script on every build for a path that is absent.
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        };
        for name in ["HEAD", "refs", "packed-refs"] {
            watch_git(name);
        }
        // Whether the tree is clean can change with any source, and every
        // crate that speaks IPC is compiled again when this script runs. Only
        // a release build pays that; any other says that it did not look.
        let released = std::env::var("PROFILE").is_ok_and(|profile| profile == "release");
        if released {
            watch_git("index");
            for path in ["crates", "src-tauri", "Cargo.toml", "Cargo.lock"] {
                println!("cargo:rerun-if-changed={}", root.join(path).display());
            }
        }
        let commit = git(root, &["rev-parse", "HEAD"]);
        let committed = git(
            root,
            &[
                "show",
                "--no-patch",
                "--date=iso-strict-local",
                "--format=%cd",
                "HEAD",
            ],
        );
        // Without the lock `git status` leaves the index, watched above, alone.
        let status = [
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "--untracked-files=normal",
        ];
        let state = if !released {
            "unchecked"
        } else if git(root, &status).is_empty() {
            "clean"
        } else {
            "dirty"
        }
        .to_owned();
        let tags = git(root, &["tag", "--points-at", "HEAD", "--sort=refname"]);
        let release = if tags.is_empty() {
            "unreleased".to_owned()
        } else {
            tags.lines().collect::<Vec<_>>().join(",")
        };
        (commit, committed, state, release)
    } else {
        // Archives must supply provenance explicitly; missing fields are reported as unavailable.
        let supplied = |name: &str| {
            println!("cargo:rerun-if-env-changed={name}");
            std::env::var(name).unwrap_or_else(|_| "unavailable".to_owned())
        };
        (
            supplied("REKINDLE_SOURCE_COMMIT"),
            supplied("REKINDLE_SOURCE_TIMESTAMP"),
            supplied("REKINDLE_SOURCE_STATE"),
            supplied("REKINDLE_SOURCE_RELEASE"),
        )
    };
    for (name, value) in [
        ("COMMIT", commit),
        ("COMMITTED", committed),
        ("STATE", state),
        ("RELEASE", release),
    ] {
        assert!(
            !value.is_empty() && value.len() <= 256 && value.chars().all(|c| c.is_ascii_graphic()),
            "invalid build metadata: {name}"
        );
        println!("cargo:rustc-env=REKINDLE_BUILD_{name}={value}");
    }
}
