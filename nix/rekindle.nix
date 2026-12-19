# Rekindle desktop app — Tauri 2 + SolidJS frontend, 42-crate Rust workspace.
#
# This is the primary package: the shipped desktop application.
# Separate packages for the CLI and headless daemon are in rekindle-cli.nix
# and rekindle-node.nix respectively.
#
# Build pattern follows nixpkgs Tauri app prior art (tabularis, gitbutler,
# readest): fetchPnpmDeps + pnpmConfigHook + cargo-tauri.hook inside
# rustPlatform.buildRustPackage.
#
# cargo-tauri.hook replaces buildPhase/installPhase with tauriBuildHook/
# tauriInstallHook. The install hook extracts the .deb bundle's data/usr/*
# into $out/, which includes bin/, share/applications/, and share/icons/.
# No manual desktop file or icon installation is needed.
{
  lib,
  stdenv,
  rustPlatform,
  cargo-tauri,
  fetchPnpmDeps,
  pnpmConfigHook,
  pnpm_10,
  pkg-config,
  capnproto,
  cmake,
  nodejs,
  makeBinaryWrapper,
  wrapGAppsHook4,
  # Linux build deps
  alsa-lib,
  dbus,
  gst_all_1,
  glib-networking,
  libopus,
  libsodium,
  llvmPackages,
  pipewire,
  webkitgtk_4_1,
  gtk3,
  libayatana-appindicator,
  librsvg,
  openssl,
  # Darwin
  darwin,
  curl,
  # Injected from flake.nix
  rev,
  cargoVersion,
  veilidSrc,
  cargoOutputHashes,
}:
let
  pnpm = pnpm_10;
  version = "${cargoVersion}+${lib.replaceStrings [ "-" ] [ "." ] rev}";
in
rustPlatform.buildRustPackage (finalAttrs: {
  pname = "rekindle-desktop";
  inherit version;

  strictDeps = true;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.intersection (lib.fileset.fromSource (lib.sources.cleanSource ../.)) (
      lib.fileset.unions [
        ../src
        ../src-tauri
        ../crates
        ../xtask
        ../schemas
        ../scripts
        ../logo
        ../Cargo.toml
        ../Cargo.lock
        ../package.json
        ../pnpm-lock.yaml
        ../index.html
        ../vite.config.ts
        ../tsconfig.json
        ../tsconfig.node.json
      ]
    );
  };

  cargoLock = {
    lockFile = ../Cargo.lock;
    outputHashes = cargoOutputHashes;
  };

  # Inject the patched veilid-core source so Cargo resolves the
  # [patch.crates-io] entry without network access.
  postUnpack = ''
    mkdir -p $sourceRoot/.cargo
    cat >> $sourceRoot/.cargo/config.toml <<EOF

    # Nix: override git dep with local path for reproducibility
    [patch.crates-io]
    veilid-core = { path = "${veilidSrc}/veilid-core" }
    EOF
  '';

  # Disable the Tauri updater and set the version in tauri.conf.json
  postPatch = ''
    substituteInPlace src-tauri/tauri.conf.json \
      --replace-fail '"version": "0.0.1"' '"version": "${version}"'
  '';

  # Pre-fetch pnpm dependencies as a fixed-output derivation.
  # Network access is permitted here; the build phase uses the
  # cached store offline via pnpmConfigHook.
  pnpmDeps = fetchPnpmDeps {
    inherit (finalAttrs) pname version src;
    inherit pnpm;
    fetcherVersion = 4;
    hash = "sha256-CtG8AXRm62h870FgcNcGvEfrFvGu4iy5OfTdq5QdCGY=";
  };

  nativeBuildInputs = [
    cargo-tauri.hook
    capnproto
    cmake
    nodejs
    pkg-config
    pnpm
    pnpmConfigHook
  ]
  ++ lib.optionals stdenv.hostPlatform.isLinux [
    wrapGAppsHook4
    llvmPackages.libclang
  ]
  ++ lib.optionals stdenv.hostPlatform.isDarwin [
    darwin.autoSignDarwinBinariesHook
    makeBinaryWrapper
  ];

  buildInputs = [
    libsodium
    openssl
  ]
  ++ lib.optional stdenv.hostPlatform.isDarwin curl
  ++ lib.optionals stdenv.hostPlatform.isLinux [
    alsa-lib
    dbus
    glib-networking
    gst_all_1.gstreamer
    gst_all_1.gst-plugins-base
    gst_all_1.gst-plugins-good
    libopus
    pipewire
    webkitgtk_4_1
    gtk3
    libayatana-appindicator
    librsvg
  ];

  env = {
    SODIUM_USE_PKG_CONFIG = "1";
    CMAKE_POLICY_VERSION_MINIMUM = "3.5";
    OPENSSL_NO_VENDOR = true;
    COREPACK_ENABLE_STRICT = 0;
  }
  // lib.optionalAttrs stdenv.hostPlatform.isLinux {
    LIBCLANG_PATH = "${llvmPackages.libclang.lib}/lib";
    BINDGEN_EXTRA_CLANG_ARGS = "-isystem ${llvmPackages.libclang.lib}/lib/clang/${lib.versions.major llvmPackages.libclang.version}/include -isystem ${stdenv.cc.libc.dev}/include";
  };

  # Build the frontend before cargo-tauri.hook runs the Rust build.
  # pnpmConfigHook has already run pnpm install --offline at this point.
  preBuild = ''
    pnpm build
  '';

  doCheck = false;

  # Libraries loaded via dlopen at runtime that wrapGAppsHook4 cannot
  # discover automatically. Inject them into gappsWrapperArgs.
  preFixup = lib.optionalString stdenv.hostPlatform.isLinux ''
    gappsWrapperArgs+=(
      --prefix LD_LIBRARY_PATH : "${
        lib.makeLibraryPath [
          libayatana-appindicator
          libsodium
          libopus
          alsa-lib
          pipewire
          dbus
        ]
      }"
    )
  '';

  # On Darwin, cargo-tauri.hook extracts .app to $out/Applications/.
  # Create a bin/ wrapper for CLI invocation.
  postInstall = lib.optionalString stdenv.hostPlatform.isDarwin ''
    makeBinaryWrapper $out/Applications/Rekindle.app/Contents/MacOS/Rekindle $out/bin/rekindle-desktop
  '';

  passthru = {
    inherit version;
  };

  meta = {
    description = "Rekindle - Xfire rebuilt as a decentralized Tauri 2 app";
    homepage = "https://github.com/ScopeCreep-zip/Rekindle";
    license = lib.licenses.mit;
    inherit (cargo-tauri.hook.meta) platforms;
    mainProgram = "rekindle-desktop";
  };
})
