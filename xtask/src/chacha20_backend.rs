//! The stock, yanked ChaCha20 release must omit x86 SIMD.

use std::{path::Path, process::Command};

use anyhow::{ensure, Context, Result};
use serde_json::Value;
use toml_edit::DocumentMut;

const TARGET: &str = "cfg(any(target_arch = \"x86\", target_arch = \"x86_64\"))";
const FLAG: &str = "chacha20_backend=\"soft\"";

pub(crate) fn check(root: &Path) -> Result<()> {
    let config: DocumentMut = std::fs::read_to_string(root.join(".cargo/config.toml"))?.parse()?;
    let flags = config["target"][TARGET]["rustflags"]
        .as_array()
        .context("missing x86 ChaCha20 soft backend rustflags")?;
    ensure!(
        flags
            .iter()
            .filter_map(toml_edit::Value::as_str)
            .eq(["--cfg", FLAG]),
        "x86 must select the software ChaCha20 backend"
    );
    for workflow in std::fs::read_dir(root.join(".github/workflows"))? {
        let path = workflow?.path();
        if matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("yaml" | "yml")
        ) {
            let content = std::fs::read_to_string(&path)?;
            ensure!(
                !content.lines().any(|line| {
                    let key = line.trim_start().split_once(':').map_or("", |(key, _)| key);
                    key == "RUSTFLAGS"
                        || key == "CARGO_ENCODED_RUSTFLAGS"
                        || (key.starts_with("CARGO_") && key.ends_with("_RUSTFLAGS"))
                }),
                "{} overrides Cargo rustflags",
                path.display()
            );
        }
    }
    if cfg!(any(target_arch = "x86", target_arch = "x86_64")) {
        check_archive(root)?;
    } else {
        println!("    verified x86 ChaCha20 configuration");
    }
    Ok(())
}

fn check_archive(root: &Path) -> Result<()> {
    let compiler = Command::new("rustc").arg("-vV").output()?;
    ensure!(compiler.status.success(), "rustc -vV failed");
    let version = String::from_utf8(compiler.stdout)?;
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .context("missing host triple")?;
    let output = Command::new("cargo")
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "-p",
            "chacha20@0.10.1",
            "--target",
            host,
            "--message-format=json",
            "-vv",
        ])
        .output()?;
    let build_log = String::from_utf8_lossy(&output.stderr);
    ensure!(
        output.status.success(),
        "ChaCha20 build failed: {build_log}"
    );
    for rustc in build_log
        .lines()
        .filter(|line| line.contains("--crate-name chacha20"))
    {
        ensure!(
            rustc.contains(FLAG),
            "rustc omitted the ChaCha20 software backend cfg"
        );
    }
    let archive = String::from_utf8(output.stdout)?
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| {
            event["reason"] == "compiler-artifact" && event["target"]["name"] == "chacha20"
        })
        .find_map(|event| {
            event["filenames"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .find(|name| {
                    Path::new(name)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("rlib"))
                })
                .map(str::to_owned)
        })
        .context("cargo emitted no ChaCha20 archive")?;
    let symbols = Command::new("nm").arg("-C").arg(&archive).output()?;
    ensure!(
        symbols.status.success(),
        "nm failed on the ChaCha20 archive"
    );
    let symbols = String::from_utf8_lossy(&symbols.stdout);
    ensure!(
        !symbols.contains("backends::sse2") && !symbols.contains("backends::avx2"),
        "ChaCha20 archive contains x86 SIMD symbols"
    );
    // The software backend is inlined, so the archive can carry its source
    // location without a matching linker symbol.
    let bytes = std::fs::read(archive)?;
    let has_source = |backend| {
        let source = format!("backends{}{backend}.rs", std::path::MAIN_SEPARATOR);
        bytes
            .windows(source.len())
            .any(|window| window == source.as_bytes())
    };
    ensure!(
        has_source("soft") && !has_source("sse2") && !has_source("avx2"),
        "ChaCha20 archive must contain the software backend and omit x86 SIMD"
    );
    Ok(())
}
