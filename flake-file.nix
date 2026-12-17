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
            typescript-language-server
            svelte-language-server
            vscode-js-debug
            nil
            lean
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
            export JS_DEBUG_DAP_SERVER="${pkgs.vscode-js-debug}/lib/node_modules/js-debug/dist/src/dapDebugServer.js";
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
