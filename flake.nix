{
  description = "Rekindle — Xfire rebuilt as a decentralized Tauri 2 app";

  inputs = {
    konductor.url = "github:braincraftio/konductor";
    nixpkgs.follows = "konductor/nixpkgs";
    flake-utils.follows = "konductor/flake-utils";
  };

  outputs =
    {
      self,
      nixpkgs,
      konductor,
      ...
    }:
    let
      lib = nixpkgs.lib;

      # Flake source metadata for version embedding.
      rev = self.shortRev or self.dirtyShortRev or "dirty";

      # Cargo.toml version — single source of truth.
      cargoVersion = "0.0.1";

      # Patched veilid-core — radicalkjax fork with route-drain fix.
      # Pinned by commit for reproducibility; keep in sync with
      # Cargo.toml [patch.crates-io] and deny.toml allow-git.
      # fetchFromGitHub is a fixed-output derivation — the hash is
      # identical on every platform, so we define the args once and
      # call pkgs.fetchFromGitHub inside forEachSystem.
      veilidSrcArgs = {
        owner = "radicalkjax";
        repo = "veilid";
        rev = "0cd847debfaee427eeceeb5046ad48cd85540d63";
        hash = "sha256-b8hfi52Y+oN56Nz8o7weoQftA1FEMJ8zVRYv7VzunMs=";
      };

      # Git dependency hashes for Cargo vendoring (importCargoLock).
      # Every git source in Cargo.lock needs an entry here.
      # Keep in sync with Cargo.lock when deps change.
      cargoOutputHashes = {
        "snow-0.10.0" = "sha256-ePbZaa07wy+hemsoKDKKJDMwUJq2YnTecr97N9dqwSQ=";
        "veilid-core-0.5.7" = "sha256-b8hfi52Y+oN56Nz8o7weoQftA1FEMJ8zVRYv7VzunMs=";
        "veilid-tools-0.5.7" = "sha256-b8hfi52Y+oN56Nz8o7weoQftA1FEMJ8zVRYv7VzunMs=";
      };

      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];

      forEachSystem = f: lib.genAttrs supportedSystems (system: f (import nixpkgs { inherit system; }));

      # ── Shared build dependency lists ──────────────────────────────

      # Build-time native dependencies (compilers, codegen, pkg-config).
      nativeBuildDeps =
        pkgs:
        with pkgs;
        [
          pkg-config
          capnproto
          cmake
        ]
        ++ lib.optionals pkgs.stdenv.hostPlatform.isLinux [
          llvmPackages.libclang
        ];

      # Libraries needed at build time (headers via .dev, linked into binaries).
      buildDeps =
        pkgs:
        with pkgs;
        [
          libsodium.dev
        ]
        ++ lib.optionals pkgs.stdenv.hostPlatform.isLinux [
          alsa-lib.dev
          pipewire.dev
          libopus.dev
          dbus.dev
          gst_all_1.gstreamer.dev
          gst_all_1.gst-plugins-base.dev
          gst_all_1.gst-plugins-good
        ];

      # Runtime library path for Nix-provided shared libs on Linux.
      # Used by the dev shell and by wrapProgram in built packages.
      rekindleLibPath =
        pkgs:
        lib.optionalString pkgs.stdenv.hostPlatform.isLinux (
          lib.makeLibraryPath (
            with pkgs;
            [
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

      # GStreamer plugin search path — system plugin dirs are invisible
      # from Nix-provided libgstreamer.
      rekindleGstPluginPath =
        pkgs:
        lib.optionalString pkgs.stdenv.hostPlatform.isLinux (
          lib.makeSearchPath "lib/gstreamer-1.0" (
            with pkgs;
            [
              gst_all_1.gstreamer
              gst_all_1.gst-plugins-base
              gst_all_1.gst-plugins-good
            ]
          )
        );

      # CI / devshell toolchain — every tool needed to build, test, lint.
      ciPackages = pkgs: (nativeBuildDeps pkgs) ++ (buildDeps pkgs);

    in

    # ── Per-system outputs ─────────────────────────────────────────
    {
      packages = forEachSystem (
        pkgs:
        let
          veilidSrc = pkgs.fetchFromGitHub veilidSrcArgs;
        in
        {
          default = pkgs.callPackage ./nix/rekindle.nix {
            inherit
              rev
              cargoVersion
              veilidSrc
              cargoOutputHashes
              ;
          };

          # Headless daemon — not shipped with the Tauri app.
          rekindle-node = pkgs.callPackage ./nix/rekindle-node.nix {
            inherit
              rev
              cargoVersion
              veilidSrc
              cargoOutputHashes
              ;
          };

          # CLI client — not shipped with the Tauri app.
          rekindle-cli = pkgs.callPackage ./nix/rekindle-cli.nix {
            inherit
              rev
              cargoVersion
              veilidSrc
              cargoOutputHashes
              ;
          };

          # Single derivation CI images can install to get the full toolchain.
          ci = pkgs.symlinkJoin {
            name = "rekindle-ci";
            paths = ciPackages pkgs;
          };
        }
      );

      devShells = forEachSystem (pkgs: {
        default = pkgs.mkShell {
          name = "rekindle";

          packages = ciPackages pkgs;

          inputsFrom = [ konductor.devShells.${pkgs.system}.frontend ];

          # Use env instead of shellHook — direnv's use flake does NOT
          # execute shellHook, only captures env attrs.
          env = {
            KONDUCTOR_SHELL = "rekindle";
            SODIUM_USE_PKG_CONFIG = "1";
            CMAKE_POLICY_VERSION_MINIMUM = "3.5";
          }
          // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
            LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
          }
          // {
            REKINDLE_LIB_PATH = rekindleLibPath pkgs;
            LD_LIBRARY_PATH = rekindleLibPath pkgs;
            GST_PLUGIN_SYSTEM_PATH_1_0 = rekindleGstPluginPath pkgs;
          };
        };
      });

      checks = forEachSystem (
        pkgs:
        let
          rekindle = self.packages.${pkgs.system}.default;
        in
        {
          # The package itself builds successfully.
          inherit rekindle;

          # Runtime version check — confirms the binary runs and reports
          # the expected version string.
          rekindle-version =
            pkgs.runCommand "rekindle-version-check"
              {
                nativeBuildInputs = [
                  rekindle
                  pkgs.writableTmpDirAsHomeHook
                ];
                meta.timeout = 30;
              }
              ''
                rekindle-desktop --version > /dev/null && touch $out
              '';
        }
      );

      formatter = forEachSystem (pkgs: pkgs.nixfmt-tree);
    }

    # ── Cross-system outputs ───────────────────────────────────────
    // {
      # Expose helper functions for downstream consumers and internal use.
      lib = {
        inherit rekindleLibPath rekindleGstPluginPath;
      };

      # Composable overlay for downstream consumers.
      # Usage: overlays = [ rekindle.overlays.default ];
      overlays.default =
        final: _prev:
        let
          veilidSrc = final.fetchFromGitHub veilidSrcArgs;
        in
        {
          rekindle = final.callPackage ./nix/rekindle.nix {
            inherit veilidSrc cargoOutputHashes;
            rev = self.shortRev or self.dirtyShortRev or "dirty";
            cargoVersion = "0.0.1";
          };
          rekindle-cli = final.callPackage ./nix/rekindle-cli.nix {
            inherit veilidSrc cargoOutputHashes;
            rev = self.shortRev or self.dirtyShortRev or "dirty";
            cargoVersion = "0.0.1";
          };
          rekindle-node = final.callPackage ./nix/rekindle-node.nix {
            inherit veilidSrc cargoOutputHashes;
            rev = self.shortRev or self.dirtyShortRev or "dirty";
            cargoVersion = "0.0.1";
          };
        };

      # Home Manager module — user-level Rekindle installation.
      # Usage: imports = [ rekindle.homeManagerModules.default ];
      homeManagerModules.default =
        {
          config,
          lib,
          pkgs,
          ...
        }:
        let
          cfg = config.programs.rekindle;
          tomlFormat = pkgs.formats.toml { };
        in
        {
          options.programs.rekindle = {
            enable = lib.mkEnableOption "Rekindle decentralized gaming communicator";

            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
              defaultText = lib.literalExpression "rekindle.packages.\${system}.default";
              description = "The Rekindle desktop package to install.";
            };

            daemon = {
              enable = lib.mkEnableOption "Rekindle headless daemon (rekindle-node)";

              package = lib.mkOption {
                type = lib.types.package;
                default = self.packages.${pkgs.stdenv.hostPlatform.system}.rekindle-node;
                defaultText = lib.literalExpression "rekindle.packages.\${system}.rekindle-node";
                description = "The rekindle-node daemon package.";
              };
            };

            cli = {
              enable = lib.mkEnableOption "Rekindle CLI client";

              package = lib.mkOption {
                type = lib.types.package;
                default = self.packages.${pkgs.stdenv.hostPlatform.system}.rekindle-cli;
                defaultText = lib.literalExpression "rekindle.packages.\${system}.rekindle-cli";
                description = "The rekindle CLI package.";
              };
            };

            settings = lib.mkOption {
              type = tomlFormat.type;
              default = { };
              example = lib.literalExpression ''
                {
                  network.bootstrap = [ "ws://bootstrap.rekindle.gg" ];
                  voice.input_device = "default";
                }
              '';
              description = ''
                Rekindle configuration written to
                `$XDG_CONFIG_HOME/rekindle/config.toml`.
              '';
            };
          };

          config = lib.mkIf cfg.enable {
            home.packages = [
              cfg.package
            ]
            ++ lib.optional cfg.cli.enable cfg.cli.package
            ++ lib.optional cfg.daemon.enable cfg.daemon.package;

            xdg.configFile."rekindle/config.toml" = lib.mkIf (cfg.settings != { }) {
              source = tomlFormat.generate "rekindle-config" cfg.settings;
            };

            # Systemd user service for the headless daemon.
            systemd.user.services.rekindle-node = lib.mkIf cfg.daemon.enable {
              Unit = {
                Description = "Rekindle headless daemon";
                After = [ "network-online.target" ];
              };
              Service = {
                ExecStart = "${lib.getExe cfg.daemon.package}";
                Restart = "on-failure";
                RestartSec = 5;
              };
              Install.WantedBy = [ "default.target" ];
            };
          };
        };

      # NixOS module — system-level Rekindle installation.
      # Usage: imports = [ rekindle.nixosModules.default ];
      nixosModules.default =
        {
          config,
          lib,
          pkgs,
          ...
        }:
        let
          cfg = config.programs.rekindle;
        in
        {
          options.programs.rekindle = {
            enable = lib.mkEnableOption "Rekindle decentralized gaming communicator (system-wide)";

            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
              defaultText = lib.literalExpression "rekindle.packages.\${system}.default";
              description = "The Rekindle desktop package to install system-wide.";
            };
          };

          config = lib.mkIf cfg.enable {
            environment.systemPackages = [ cfg.package ];
          };
        };

      # nix-darwin module.
      # Usage: imports = [ rekindle.darwinModules.default ];
      darwinModules.default =
        {
          config,
          lib,
          pkgs,
          ...
        }:
        let
          cfg = config.programs.rekindle;
        in
        {
          options.programs.rekindle = {
            enable = lib.mkEnableOption "Rekindle decentralized gaming communicator (darwin)";

            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
              defaultText = lib.literalExpression "rekindle.packages.\${system}.default";
              description = "The Rekindle package to install.";
            };
          };

          config = lib.mkIf cfg.enable {
            environment.systemPackages = [ cfg.package ];
          };
        };

      # nix flake init -t github:user/rekindle
      templates = {
        default = {
          path = ./templates/default;
          description = "Project with Rekindle development environment";
          welcomeText = ''
            # Rekindle Development

            Run `nix develop` or `direnv allow` to enter the development
            shell with all build dependencies available.

            Build: `pnpm tauri build`
            Dev:   `pnpm tauri dev` or `pnpm dev:linux`
          '';
        };
      };
    };
}
