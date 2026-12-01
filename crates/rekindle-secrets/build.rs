fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH");
    if matches!(arch.as_deref(), Ok("x86" | "x86_64")) {
        assert_eq!(
            std::env::var("CARGO_CFG_CHACHA20_BACKEND").as_deref(),
            Ok("soft"),
            "ChaCha20 0.10.1 requires the software backend on x86. Use the workspace Cargo target flags."
        );
    }
}
