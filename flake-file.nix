{ config, ... }:
{
  inputs = {
    flake-file.url = "github:denful/flake-file";
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
  };

  flake-file.outputs = "flake-module";

  outputs = inputs:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      forAllSystems = f: inputs.nixpkgs.lib.genAttrs systems (system: f inputs.nixpkgs.legacyPackages.${system});
    in
    {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = (with pkgs; [
            cargo
            rustc
            rust-analyzer
            rustfmt
            clippy
            lldb
            gdb
            git
            nodejs
            pnpm
            just
            pkg-config
          ]) ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
            pkgs.dbus
            pkgs.gtk3
            pkgs.webkitgtk_4_1
            pkgs.libsoup_3
            pkgs.librsvg
            pkgs.xz
          ];
          shellHook = ''
            export RUST_SRC_PATH="${pkgs.rustPlatform.rustLibSrc}";
            ${pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
              export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath [ pkgs.xz pkgs.stdenv.cc.cc.lib ]}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}";
            ''}
          '';
        };
      });

      packages = forAllSystems (pkgs: {
        write-flake = config.flake-file.apps.write-flake pkgs;
        write-inputs = config.flake-file.apps.write-inputs pkgs;
        write-lock = config.flake-file.apps.write-lock pkgs;
      });
    };
}
