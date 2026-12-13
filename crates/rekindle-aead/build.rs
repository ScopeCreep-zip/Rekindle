//! Builds the vendored libaegis for the `aegis` feature.
//!
//! Every implementation of every variant is compiled on every target, as
//! libaegis's own builds do (`vendored/libaegis/build.zig`,
//! `CMakeLists.txt`) and as its author's Rust crate does
//! (`jedisct1/rust-aegis` `build.rs`). An implementation file guards itself
//! by architecture (`#if defined(__aarch64__)`) and sets the instruction
//! sets of its own functions (`#pragma GCC target`). A variant's dispatcher
//! names the implementations of the target's architecture, so a build that
//! leaves one out fails to link on that architecture.
//!
//! The compiler is given no flag that lets code outside those files use an
//! instruction-set extension: the software implementation and the CPU
//! detection run on every processor of the target.

fn main() -> std::io::Result<()> {
    #[cfg(feature = "aegis")]
    aegis()?;
    Ok(())
}

/// The variants: each directory's C files are the variant's dispatcher and
/// its implementations.
#[cfg(feature = "aegis")]
const VARIANTS: [&str; 6] = [
    "aegis128l",
    "aegis128x2",
    "aegis128x4",
    "aegis256",
    "aegis256x2",
    "aegis256x4",
];

/// The files of `common/` the variants need. `keccak.c` and `raf/` are the
/// random-access file API's, which nothing of this crate calls.
#[cfg(feature = "aegis")]
const COMMON: [&str; 3] = ["common/common.c", "common/cpu.c", "common/softaes.c"];

#[cfg(feature = "aegis")]
fn aegis() -> std::io::Result<()> {
    let src = std::path::Path::new("vendored/libaegis/src");
    println!("cargo:rerun-if-changed={}", src.display());
    let mut build = cc::Build::new();
    build.files(COMMON.map(|file| src.join(file)));
    for variant in VARIANTS {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(src.join(variant))? {
            let path = entry?.path();
            if path.extension().is_some_and(|extension| extension == "c") {
                files.push(path);
            }
        }
        // A directory is listed in no order, and the archive's members are
        // in the order the files are given.
        files.sort();
        build.files(files);
    }
    build
        .include(src.join("include"))
        .opt_level(3)
        .flag_if_supported("-Wno-unused-command-line-argument")
        .flag_if_supported("-Wno-unknown-pragmas")
        // These enable the intrinsics' types where a compiler needs the
        // flag beside the pragma. None lets the compiler emit an extension
        // in code that does not ask for it.
        .flag_if_supported("-mcrypto")
        .flag_if_supported("-mneon")
        .flag_if_supported("-maes")
        .compile("aegis");
    Ok(())
}
