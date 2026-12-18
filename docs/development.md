# Development

Teff is a Rust workspace with a bundled TypeScript/ProseMirror editor UI and a
separate fuzz workspace. All tooling is provided by the Nix flake.

## Nix devshell

Enter the devshell with:

```bash
nix develop
```

The repository `.envrc` contains `use flake`, so direnv users enter the same
shell automatically.

The devshell provides `cargo`, `rustc`, `rust-analyzer`, `rustfmt`, `clippy`,
`lldb`, `gdb`, `git`, `nodejs`, `pnpm`, `typescript-language-server`,
`svelte-language-server`, `vscode-js-debug`, `nil`, `lean`, `just`, and
`pkg-config`. On Linux it also provides `dbus`, `gtk3`, `webkitgtk_4_1`,
`libsoup_3`, `librsvg`, and `xz` for the Tauri desktop build. It exports
`RUST_SRC_PATH` from the Nix Rust library sources and `JS_DEBUG_DAP_SERVER` for
the JavaScript debugger. Locked tool versions and dependency pins are recorded
in [docs/DEPENDENCIES.md](DEPENDENCIES.md).

The flake uses `flake-parts` and the `git-hooks.nix` flake-parts module in
`flake.nix`. After changing inputs, update the lock file with:

```bash
nix flake lock
```

Entering the devshell installs the `pre-commit` hook. Commit from an active
devshell (for example through `direnv`) so the hook can find its tools and
frontend dependencies. Run all hooks manually with:

```bash
pre-commit run --all-files
```

The hook checks Rust formatting, Clippy, workspace tests and build, fuzz
regression tests, frontend typecheck/tests/build, and the Lean model files.
Install frontend dependencies first with
`pnpm install --frozen-lockfile` in `crates/teff-desktop/ui`. The A25 real-UI
scenario is not part of the commit hook because it needs a graphical session
and `WebKitWebDriver`.

The workspace MSRV is Rust 1.92 with edition 2024. Crates inherit shared
dependency pins from `[workspace.dependencies]` in the root `Cargo.toml` using
`workspace = true`.

## Project layout

| Path | Role |
|---|---|
| `crates/teff-merkle` | SHA-1 digest and domain-separated Merkle tree primitives. |
| `crates/teff-core` | Pure review domain: UUIDv7 IDs, anchors, findings, proposals, decisions, histories, merge rules, quarantine logic, validation outcomes, and CI status aggregation. No parsing, Git, UI, MCP, or filesystem work. |
| `crates/teff-format` | Lossless Markdown footnote and XML codec. Maps raw bytes to core records and preserves malformed regions as quarantined bytes. |
| `crates/teff-git` | Typed adapter over the system Git CLI. |
| `crates/teff-merge` | Pure semantic three-way merge for Teff documents. |
| `crates/teff-service` | Shared application boundary for CLI, MCP, and desktop. Owns advisory file locking, atomic writes, persistence, and operations. |
| `crates/teff-cli` | `teff` binary with the read-only `check` command. |
| `crates/teff-mcp` | Offline stdio Model Context Protocol server. |
| `crates/teff-desktop` | Tauri desktop shell; `ui/` contains the bundled ProseMirror and TypeScript editor. |
| `crates/teff-scenarios` | Black-box functional scenario suite against the real service, format, core, Git, and merge APIs. |
| `fuzz/` | Separate fuzz workspace with libFuzzer targets, corpus seeds, and deterministic regression tests. |
| `model/` | Formal review model: Lean 4 files (`Integrity.lean`, `Merkle.lean`, `Recovery.lean`, `Review.lean`, `Selection.lean`), model notes, `INVARIANTS.md`, `FUNCTIONAL_SCENARIOS.md`, and `TEST_PLAN.md`. |
| `docs/` | User, architecture/reference, CLI/MCP/CI/development, and dependency documentation; `docs/README.md` is the documentation index. |

## Build and run

Build the whole Rust workspace:

```bash
cargo build --workspace
```

Run the read-only checker:

```bash
cargo run -p teff-cli -- check [--strict] path/to/file.md
```

Run the MCP stdio server:

```bash
cargo run -p teff-mcp
```

It communicates only over standard input and output and opens no network port.
See [cli.md](cli.md), [mcp.md](mcp.md), and [ci.md](ci.md).

## Desktop UI

Install frontend dependencies from the repository root:

```bash
cd crates/teff-desktop/ui
pnpm install --frozen-lockfile
cd ../
```

Available package scripts in `crates/teff-desktop/ui/package.json`:

| Command | Action |
|---|---|
| `pnpm dev` | Run Vite on `127.0.0.1:1420`. |
| `pnpm build` | Run `tsc --noEmit` and then `vite build`. |
| `pnpm typecheck` | Run `tsc --noEmit`. |
| `pnpm test` | Run `vitest run`. |
| `pnpm preview` | Run `vite preview --host 127.0.0.1`. |

Run the desktop app from the Tauri crate root `crates/teff-desktop`:

```bash
ui/node_modules/.bin/tauri dev
```

Build the desktop bundle from the same directory:

```bash
ui/node_modules/.bin/tauri build
```

Tauri runs `pnpm dev` and `pnpm build` from `ui/` through `beforeDevCommand`
and `beforeBuildCommand` in `crates/teff-desktop/tauri.conf.json`. The dev URL
is `http://127.0.0.1:1420`; the built frontend is read from `ui/dist`.

## Checks and contribution gates

The devshell pre-commit hook runs these checks for relevant file changes.
Run them directly from the repository root inside the devshell to reproduce
the hook or check everything:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
```

Run the black-box scenario suite:

```bash
direnv exec . cargo test -p teff-scenarios
```

Or, from inside a `nix develop` shell:

```bash
cargo test -p teff-scenarios
```

The scenarios cover the catalog in `crates/teff-scenarios/README.md` and
`model/FUNCTIONAL_SCENARIOS.md`. UI- and MCP-specific scenarios live in their
own crates (`crates/teff-desktop/tests` and `crates/teff-mcp/tests`).

Frontend checks, from `crates/teff-desktop/ui`:

```bash
pnpm typecheck
pnpm test
pnpm build
```

### Fuzzing

`fuzz/` is a separate Cargo workspace (`publish = false`, `cargo-fuzz = true`)
with five libFuzzer targets in `fuzz/fuzz_targets/`:

- `format_parse`
- `fixture_mutation`
- `service_external`
- `merge_triple`
- `core_history`

Each target has corpus seeds under `fuzz/corpus/<target>/`. Deterministic
regression tests in `fuzz/tests/regressions.rs` are the checked fuzz proof.
Run them from the `fuzz/` workspace:

```bash
cd fuzz
cargo test
```

The documented smoke runs used `cargo-fuzz` with `--sanitizer none` and
`RUSTC_BOOTSTRAP=1`, because the Nix Rust toolchain does not provide
AddressSanitizer support. `cargo-fuzz` is not part of the devshell package list
or root workspace dependencies. Deterministic regression tests remain the
required check.

### Model files

The Lean 4 files under `model/` are part of the specification. The devshell
includes Lean 4. Check every proof file with:

```sh
for file in model/*.lean; do lean "$file"; done
```

See the [historical verification results](verification.md#historical-verification-results).
