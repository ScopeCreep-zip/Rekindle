# Rekindle daemon (rekindled) — headless IPC bus, state management,
# and Veilid bridge.
#
# Binary name: `rekindled`
# Not shipped with the Tauri desktop app. Runs as a background service
# (systemd user unit via the Home Manager module, or standalone).
#
# Build: `nix build .#rekindle-node`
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
  gst_all_1,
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
  pname = "rekindle-node";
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
    gst_all_1.gstreamer
    gst_all_1.gst-plugins-base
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
    "rekindle-node"
  ];

  doCheck = false;

  postInstall =
    let
      runtimeLibPath = lib.optionalString stdenv.hostPlatform.isLinux (
        lib.makeLibraryPath [
          libsodium
          libopus
          alsa-lib
          pipewire
          dbus
          gst_all_1.gstreamer
          gst_all_1.gst-plugins-base
        ]
      );
    in
    lib.optionalString stdenv.hostPlatform.isLinux ''
      wrapProgram $out/bin/rekindled \
        --prefix LD_LIBRARY_PATH : "${runtimeLibPath}"
    '';

  meta = {
    description = "Rekindle daemon — headless IPC bus, state management, and Veilid bridge";
    homepage = "https://github.com/ScopeCreep-zip/Rekindle";
    license = lib.licenses.mit;
    mainProgram = "rekindled";
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
      "aarch64-darwin"
    ];
  };
}
