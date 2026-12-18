{
  description = "Teff: local-first collaborative Markdown review backed by Git";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    flake-parts.url = "github:hercules-ci/flake-parts";
    git-hooks.url = "github:cachix/git-hooks.nix";
    git-hooks.inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs =
    inputs@{ flake-parts, ... }:
    flake-parts.lib.mkFlake { inherit inputs; } {
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];

      imports = [ inputs.git-hooks.flakeModule ];

      perSystem =
        { config, pkgs, ... }:
        let
          rustFiles = "\\.rs$|Cargo\\.toml$|Cargo\\.lock$";
          frontendFiles = "^crates/teff-desktop/ui/";
          leanFiles = "^model/.*\\.lean$";
        in
        {
          pre-commit = {
            # The hooks run inside the devshell; sandboxed `nix flake check`
            # lacks the frontend node_modules and Linux desktop libraries.
            check.enable = false;

            settings.hooks = {
              rustfmt = {
                enable = true;
                formatter = false;
                files = rustFiles;
                settings = {
                  all = true;
                  check = true;
                };
              };

              clippy = {
                enable = true;
                formatter = false;
                files = rustFiles;
                settings = {
                  denyWarnings = true;
                  offline = false;
                  extraArgs = "--workspace --all-targets --locked";
                };
              };

              cargo-test = {
                enable = true;
                name = "cargo test";
                entry = "cargo test --workspace --locked";
                language = "system";
                pass_filenames = false;
                formatter = false;
                files = rustFiles;
                extraPackages = [
                  pkgs.cargo
                  pkgs.rustc
                ];
              };

              cargo-build = {
                enable = true;
                name = "cargo build";
                entry = "cargo build --workspace --locked";
                language = "system";
                pass_filenames = false;
                formatter = false;
                files = rustFiles;
                extraPackages = [
                  pkgs.cargo
                  pkgs.rustc
                ];
              };

              fuzz-test = {
                enable = true;
                name = "fuzz regression tests";
                entry = "cargo test --manifest-path fuzz/Cargo.toml --locked";
                language = "system";
                pass_filenames = false;
                formatter = false;
                files = "^fuzz/.*";
                extraPackages = [
                  pkgs.cargo
                  pkgs.rustc
                ];
              };

              frontend-typecheck = {
                enable = true;
                name = "frontend typecheck";
                entry = "pnpm --dir crates/teff-desktop/ui typecheck";
                language = "system";
                pass_filenames = false;
                formatter = false;
                files = frontendFiles;
                extraPackages = [
                  pkgs.nodejs
                  pkgs.pnpm
                ];
              };

              frontend-test = {
                enable = true;
                name = "frontend tests";
                entry = "pnpm --dir crates/teff-desktop/ui test";
                language = "system";
                pass_filenames = false;
                formatter = false;
                files = frontendFiles;
                extraPackages = [
                  pkgs.nodejs
                  pkgs.pnpm
                ];
              };

              frontend-build = {
                enable = true;
                name = "frontend build";
                entry = "pnpm --dir crates/teff-desktop/ui build";
                language = "system";
                pass_filenames = false;
                formatter = false;
                files = frontendFiles;
                extraPackages = [
                  pkgs.nodejs
                  pkgs.pnpm
                ];
              };

              lean-check = {
                enable = true;
                name = "Lean model checks";
                entry = "${pkgs.bash}/bin/bash -c 'for file in model/*.lean; do lean \"$file\" || exit 1; done'";
                language = "system";
                pass_filenames = false;
                formatter = false;
                files = leanFiles;
                extraPackages = [ pkgs.lean ];
              };
            };
          };

          devShells.default = pkgs.mkShell {
            packages =
              (with pkgs; [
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
              ])
              ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux (
                with pkgs;
                [
                  dbus
                  gtk3
                  webkitgtk_4_1
                  libsoup_3
                  librsvg
                  xz
                ]
              )
              ++ config.pre-commit.settings.enabledPackages;

            shellHook = ''
              ${config.pre-commit.shellHook}
              export RUST_SRC_PATH="${pkgs.rustPlatform.rustLibSrc}";
              export JS_DEBUG_DAP_SERVER="${pkgs.vscode-js-debug}/lib/node_modules/js-debug/dist/src/dapDebugServer.js";
              ${pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
                export LD_LIBRARY_PATH="${
                  pkgs.lib.makeLibraryPath [
                    pkgs.xz
                    pkgs.stdenv.cc.cc.lib
                  ]
                }''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}";
              ''}
            '';
          };
        };
    };
}
