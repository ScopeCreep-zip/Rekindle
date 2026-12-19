# Rekindle CLI — command-line frontend for the rekindled daemon.
#
# Binary name: `rekindle`
# Not shipped with the Tauri desktop app. Uses the OS keyring as its
# secret store (Stronghold is primary in the Tauri path).
#
# Build: `nix build .#rekindle-cli`
{
  lib,
  stdenv,
  rustPlatform,
  pkg-config,
  capnproto,
  cmake,
  makeWrapper,
  writableTmpDirAsHomeHook,
  installShellFiles,
  # Build deps
  libsodium,
  dbus,
  openssl,
  # Linux-only
  alsa-lib,
  pipewire,
  libopus,
  llvmPackages,
  # Injected from flake.nix
  rev,
  cargoVersion,
  veilidSrc,
  cargoOutputHashes,
}:
let
  version = "${cargoVersion}+${lib.replaceStrings [ "-" ] [ "." ] rev}";
in
rustPlatform.buildRustPackage {
  pname = "rekindle-cli";
  inherit version;

  strictDeps = true;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.intersection (lib.fileset.fromSource (lib.sources.cleanSource ../.)) (
      lib.fileset.unions [
        ../crates
        ../xtask
        ../schemas
        ../Cargo.toml
        ../Cargo.lock
      ]
    );
  };

  cargoLock = {
    lockFile = ../Cargo.lock;
    outputHashes = cargoOutputHashes;
  };

  postUnpack = ''
    mkdir -p $sourceRoot/.cargo
    cat >> $sourceRoot/.cargo/config.toml <<EOF

    [patch.crates-io]
    veilid-core = { path = "${veilidSrc}/veilid-core" }
    EOF
  '';

  nativeBuildInputs = [
    pkg-config
    capnproto
    cmake
    makeWrapper
    installShellFiles
    writableTmpDirAsHomeHook
  ]
  ++ lib.optionals stdenv.hostPlatform.isLinux [
    llvmPackages.libclang
  ];

  buildInputs = [
    libsodium
    openssl
  ]
  ++ lib.optionals stdenv.hostPlatform.isLinux [
    alsa-lib
    dbus
    pipewire
    libopus
  ];

  env = {
    SODIUM_USE_PKG_CONFIG = "1";
    CMAKE_POLICY_VERSION_MINIMUM = "3.5";
    OPENSSL_NO_VENDOR = true;
  }
  // lib.optionalAttrs stdenv.hostPlatform.isLinux {
    LIBCLANG_PATH = "${llvmPackages.libclang.lib}/lib";
    BINDGEN_EXTRA_CLANG_ARGS = "-isystem ${llvmPackages.libclang.lib}/lib/clang/${lib.versions.major llvmPackages.libclang.version}/include -isystem ${stdenv.cc.libc.dev}/include";
  };

  cargoBuildFlags = [
    "-p"
    "rekindle-cli"
  ];

  doCheck = false;

  postInstall = ''
    # Generate shell completions if supported
    if $out/bin/rekindle completions bash &>/dev/null; then
      installShellCompletion --cmd rekindle \
        --bash <($out/bin/rekindle completions bash) \
        --fish <($out/bin/rekindle completions fish) \
        --zsh <($out/bin/rekindle completions zsh)
    fi
  '';

  meta = {
    description = "Rekindle CLI — command-line client for the rekindled daemon";
    homepage = "https://github.com/ScopeCreep-zip/Rekindle";
    license = lib.licenses.mit;
    mainProgram = "rekindle";
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
      "aarch64-darwin"
    ];
  };
}
