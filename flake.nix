{
  description = "Firmware, web app and tools for a 44x11 LED name badge";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      # The suffixes and hashes of the prebuilt tools for each platform.
      platforms = {
        aarch64-darwin = {
          gcc = "darwin-arm64";
          gccHash = "sha256-SzW6gbvPOUTKNGzVH4HzYoq24yB7+BOq9dHHDxQG9Ks=";
          wchisp = "macos-arm64";
          wchispHash = "sha256-oX3UIvdpe/41x8g3wWv5mnGTMAvNwnbBJTMys6Aj6TY=";
        };
        x86_64-linux = {
          gcc = "linux-x64";
          gccHash = "sha256-L2aUkuExkG8hZB3j7Vy4CNF+/ycWtVHHNlH+ZlBWWl8=";
          wchisp = "linux-x64";
          wchispHash = "sha256-Z+PU6w/9PMYQ2JJ+PD9FLiEQUxo/FEBdyu+H3yGfIA0=";
        };
        aarch64-linux = {
          gcc = "linux-arm64";
          gccHash = "sha256-7LdO8ANGFHuw2beP7WJJEiRzkRrx+bUYuHNYC416dJo=";
          wchisp = "linux-aarch64";
          wchispHash = "sha256-PXR3wFxl9pCR0EFiOgbFWMVJ3Ce/4qBD2TJfMQ8u5A8=";
        };
      };

      shell =
        system: platform:
        let
          pkgs = import nixpkgs {
            inherit system;
            overlays = [ rust-overlay.overlays.default ];
          };

          # Both tools are published as binaries only, which on Linux need to
          # be pointed at the libraries of Nix.
          prebuilt =
            attributes:
            pkgs.stdenv.mkDerivation (
              {
                dontConfigure = true;
                dontBuild = true;
                dontStrip = true;
                nativeBuildInputs = pkgs.lib.optional pkgs.stdenv.hostPlatform.isLinux pkgs.autoPatchelfHook;
                buildInputs = pkgs.lib.optional pkgs.stdenv.hostPlatform.isLinux pkgs.stdenv.cc.cc.lib;
              }
              // attributes
            );

          # The vendor library needs newlib built for rv32imac/ilp32, which the
          # cross compiler in nixpkgs lacks.
          gcc = prebuilt rec {
            pname = "xpack-riscv-none-elf-gcc";
            version = "13.4.0-1";
            src = pkgs.fetchurl {
              url = "https://github.com/xpack-dev-tools/riscv-none-elf-gcc-xpack/releases/download/v${version}/xpack-riscv-none-elf-gcc-${version}-${platform.gcc}.tar.gz";
              hash = platform.gccHash;
            };
            installPhase = "cp -R . $out";
            dontFixup = pkgs.stdenv.hostPlatform.isDarwin;
          };

          # nixpkgs marks its own wchisp as broken.
          wchisp = prebuilt rec {
            pname = "wchisp";
            version = "0.3.0";
            src = pkgs.fetchurl {
              url = "https://github.com/ch32-rs/wchisp/releases/download/v${version}/wchisp-v${version}-${platform.wchisp}.tar.gz";
              hash = platform.wchispHash;
            };
            sourceRoot = ".";
            installPhase = "install -Dm755 $(find . -type f -name wchisp) $out/bin/wchisp";
            dontFixup = pkgs.stdenv.hostPlatform.isDarwin;
          };
        in
        pkgs.mkShell {
          packages = [
            (pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml)
            gcc
            wchisp
            pkgs.just
            pkgs.bun
            pkgs.biome
            pkgs.cppcheck
            pkgs.typescript
          ];
        };
    in
    {
      devShells = nixpkgs.lib.mapAttrs (system: platform: { default = shell system platform; }) platforms;
      formatter = nixpkgs.lib.mapAttrs (system: _: nixpkgs.legacyPackages.${system}.nixfmt) platforms;
    };
}
