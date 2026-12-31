{
  description = "Rekindle — Xfire rebuilt as a decentralized Tauri 2 app";

  inputs = {
    konductor.url = "github:sesameos/konductor";
    nixpkgs.follows = "konductor/nixpkgs";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay.url = "github:oxalica/rust-overlay";
    rust-overlay.inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-utils,
      konductor,
      rust-overlay,
      ...
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };

        rustToolchain = (pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml).override (old: {
          extensions = old.extensions ++ [ "rust-analyzer" ];
        });
        # Konductor includes its own Rust toolchain in the frontend shell.
        # Use the workspace toolchain for cargo, rustc, and editor tooling.
        konductorFrontend = konductor.devShells.${system}.frontend.overrideAttrs (old: {
          nativeBuildInputs =
            pkgs.lib.remove konductor.packages.${system}.rust-toolchain
              old.nativeBuildInputs;
        });

        rekindlePackages =
          with pkgs;
          [
            capnproto
            cmake
            libsodium.dev
            # The linters CI runs (.lefthook.yml, .github/workflows/lint.yml), as
            # they are: the frontend shell wraps most of them with rules of its
            # own, and here the repository's rules hold. Before it on PATH.
            actionlint
            deadnix
            gitleaks
            lychee
            markdownlint-cli2
            nixfmt
            shellcheck
            shfmt
            sqlfluff
            statix
            taplo
            typos
            zizmor
          ]
          ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
            # Tauri uses GTK 3.24, libsoup 3 and WebKitGTK 4.1 >= 2.40.
            # webkitgtk_4_1.dev also provides javascriptcoregtk-4.1.pc.
            pkg-config
            gtk3.dev
            libsoup_3.dev
            webkitgtk_4_1.dev
            libayatana-appindicator
            librsvg
            xdotool
            alsa-lib.dev
            # cpal's native PipeWire host (crates/rekindle-voice): pipewire-sys
            # finds libpipewire-0.3 through pkg-config and generates its
            # bindings with bindgen, which loads libclang at build time.
            pipewire.dev
            llvmPackages.libclang
            libopus.dev
            dbus.dev
            # Native video capture (crates/rekindle-video-capture):
            # gstreamer-rs needs the dev headers; the plugins provide
            # v4l2src/jpegdec/vp8enc at dev-shell runtime.
            gst_all_1.gstreamer.dev
            gst_all_1.gst-plugins-base.dev
            gst_all_1.gst-plugins-good
          ];

        # Runtime library path for Nix-provided shared libs on Linux.
        rekindleLibPath = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux (
          pkgs.lib.makeLibraryPath (
            with pkgs;
            [
              gtk3
              libsoup_3
              webkitgtk_4_1
              libayatana-appindicator
              xdotool
              libsodium
              libopus
              alsa-lib
              pipewire
              dbus
              gst_all_1.gstreamer
              gst_all_1.gst-plugins-base
              gst_all_1.gst-plugins-good
            ]
          )
        );

        # GStreamer plugin search path for the dev shell — the system
        # plugin dirs are invisible from Nix-provided libgstreamer.
        rekindleGstPluginPath = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux (
          pkgs.lib.makeSearchPath "lib/gstreamer-1.0" (
            with pkgs;
            [
              gst_all_1.gstreamer
              gst_all_1.gst-plugins-base
              gst_all_1.gst-plugins-good
            ]
          )
        );

      in
      {
        devShells.frontend = self.devShells.${system}.default;
        devShells.default = pkgs.mkShell {
          name = "rekindle";
          packages = [ rustToolchain ] ++ rekindlePackages;
          inputsFrom = [ konductorFrontend ];

          # Use env instead of shellHook — direnv's use flake does NOT
          # execute shellHook, only captures env attrs.
          env = {
            KONDUCTOR_SHELL = "rekindle";
            SODIUM_USE_PKG_CONFIG = "1";
          }
          // pkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
            LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
          }
          // {
            REKINDLE_LIB_PATH = rekindleLibPath;
            LD_LIBRARY_PATH = rekindleLibPath;
            GST_PLUGIN_SYSTEM_PATH_1_0 = rekindleGstPluginPath;
          };
        };
      }
    );
}
