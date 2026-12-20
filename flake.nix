{
  description = "Rekindle — Xfire rebuilt as a decentralized Tauri 2 app";

  inputs = {
    konductor.url = "github:braincraftio/konductor";
    nixpkgs.follows = "konductor/nixpkgs";
  };

  outputs =
    {
      nixpkgs,
      konductor,
      ...
    }:
    let
      # The systems Konductor builds its devShells for (its flake.nix
      # supportedSystems); konductor.devShells.<system>.frontend exists only there.
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
    in
    {
      devShells = nixpkgs.lib.genAttrs systems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };

          rekindlePackages =
            with pkgs;
            [
              capnproto
              protobuf
              cmake
              gnuplot
              nasm
              libsodium.dev
            ]
            ++ pkgs.lib.optionals pkgs.stdenv.isLinux [
              # User-mode CPU emulation for rekindle-hash's ISA matrix
              # (crates/rekindle-hash/scripts/isa-matrix.sh).
              qemu-user
              linuxPackages.perf
              alsa-lib.dev
              libopus.dev
              libseccomp.dev
              dbus.dev
            ];

          # Runtime library path for Nix-provided shared libs on Linux.
          rekindleLibPath = pkgs.lib.optionalString pkgs.stdenv.isLinux (
            pkgs.lib.makeLibraryPath (
              with pkgs;
              [
                libsodium
                libopus
                libseccomp
                alsa-lib
                dbus
              ]
            )
          );

        in
        {
          default = pkgs.mkShell {
            name = "rekindle";
            packages = rekindlePackages;
            inputsFrom = [ konductor.devShells.${system}.frontend ];

            # Use env instead of shellHook — direnv's use flake does NOT
            # execute shellHook, only captures env attrs.
            env = {
              KONDUCTOR_SHELL = "rekindle";
              SODIUM_USE_PKG_CONFIG = "1";
              REKINDLE_LIB_PATH = rekindleLibPath;
              LD_LIBRARY_PATH = rekindleLibPath;
            };
          };
        }
      );
    };
}
