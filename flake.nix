{
  description = "amlyric — Apple Music desktop lyric bubbles (Windows Rust overlay, macOS Swift port)";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;

      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];

      eachSystem = f: lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});

      # Only this crate is platform-neutral. The root crate, `amlyric-audio` and
      # `amlyric-playback` reach into Windows APIs and cannot be built here.
      pureCrate = "amlyric-core";

      rustTools = pkgs: [
        pkgs.cargo
        pkgs.rustc
        pkgs.rustfmt
        pkgs.clippy
      ];

      # The two crates that build off Windows; everything else reaches Win32.
      rustCheck =
        pkgs: crate:
        pkgs.rustPlatform.buildRustPackage {
          pname = crate;
          version = "0.1.0";
          src = self;
          cargoLock.lockFile = ./Cargo.lock;
          cargoBuildFlags = [
            "-p"
            crate
          ];
          cargoTestFlags = [
            "-p"
            crate
          ];
          # Library/staticlib only: the tests are the result.
          installPhase = "mkdir -p $out";
        };
    in
    {
      devShells = eachSystem (pkgs: {
        default = pkgs.mkShell {
          packages = rustTools pkgs;

          shellHook = ''
            echo "amlyric dev shell — Rust $(rustc --version | cut -d' ' -f2)"
            echo "  cargo test -p ${pureCrate}   # platform-neutral model, runs on any host"
            echo "  cargo test -p amlyric-ffi    # C ABI the macOS app links"
            echo "  cargo fmt --all --check"
            if [ "$(uname -s)" = Darwin ]; then
              echo "  macOS port: cd macos && swift build   # Swift comes from Xcode CLT, not Nix"
            fi
          '';
        };
      });

      checks = eachSystem (pkgs: {
        # Cheap, dependency-free: the workspace manifests are all cargo fmt needs.
        fmt = pkgs.stdenvNoCC.mkDerivation {
          name = "amlyric-cargo-fmt";
          src = self;
          nativeBuildInputs = [
            pkgs.cargo
            pkgs.rustfmt
          ];
          dontConfigure = true;
          buildPhase = ''
            export CARGO_HOME=$(mktemp -d)
            cargo fmt --all --check
          '';
          installPhase = "touch $out";
        };

        # Hermetic build + test of the crates that run on Linux/macOS.
        # `cargoLock.lockFile` vendors the whole workspace lock once; the flags
        # keep the Windows-only members out of the build.
        core = rustCheck pkgs "amlyric-core";
        ffi = rustCheck pkgs "amlyric-ffi";
      });

      packages = eachSystem (pkgs: {
        core = self.checks.${pkgs.stdenv.hostPlatform.system}.core;
        ffi = self.checks.${pkgs.stdenv.hostPlatform.system}.ffi;
      });

      formatter = eachSystem (pkgs: pkgs.nixfmt);
    };
}
