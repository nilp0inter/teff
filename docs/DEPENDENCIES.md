# Dependencies

Current as of 2026-12-16. Versions are pinned exactly in root `Cargo.toml`
under `[workspace.dependencies]`; crate manifests should inherit them with
`workspace = true`. Workspace MSRV is Rust 1.92 (2024 edition), set by
`tauri` 2.13.1.

The Nix devshell is generated from `flake-file.nix` by `flake-file`; the
committed `flake.nix` must be regenerated with `nix run .#write-flake`, never
edited by hand. The locked devshell provides Rust 1.99.1, Cargo 1.99.0,
rust-analyzer 2026-12-07, rustfmt 1.10.0, Clippy 0.1.99, Git 2.56.1,
Node.js 24.22.3 and pnpm 12.9.0, satisfying the MSRV.

Crates.io adoption figures below are total and recent (90-day) downloads from
the crates.io API, with the latest release date.

## Runtime and library dependencies

| Crate | Pin | Maintenance and adoption evidence | Choice and remaining custom code |
|---|---|---|---|
| `pulldown-cmark` | `=0.13.6` | 247M / 92.7M downloads; released 2026-10-30; MSRV 1.71.1; active [repo](https://github.com/raphlinus/pulldown-cmark). | CommonMark pull parser giving event offsets. Custom code still owns Teff marker/footnote association, ambiguity detection, byte-exact round-tripping, and public-view extraction. [crates.io](https://crates.io/crates/pulldown-cmark) |
| `roxmltree` | `=0.21.3` | 136M / 61.3M downloads; released 2026-12-11; MSRV 1.60; active [repo](https://github.com/RazrFalcon/roxmltree). | Read-only XML tree for inspecting OOXML/XML documents. Custom code owns schema interpretation, validation, and mapping to Teff concepts. [crates.io](https://crates.io/crates/roxmltree) |
| `quick-xml` | `=0.42.0` | 644M / 225M downloads; released 2026-08-22; MSRV 1.86; active [repo](https://github.com/tafia/quick-xml). | Streaming XML reader/writer for large or rewritten documents. Custom code owns element-level transformations, preservation rules, and error policy. [crates.io](https://crates.io/crates/quick-xml) |
| `diffy` | `=0.5.2` (`std`) | 23.1M / 7.4M downloads; released 2026-08-31; MSRV 1.85.0; active [repo](https://github.com/bmwill/diffy) (last push 2026-10-08). | Line-oriented three-way UTF-8 merge via `merge`/`MergeOptions` with default `ConflictStyle::Diff3` or `ConflictStyle::Merge`; conflicts return `Err(String)` with markers. Custom code owns policy, structured conflict extraction/parsing, Markdown-aware reconciliation, and byte/line-ending preservation. [crates.io](https://crates.io/crates/diffy) |
| `sha1` | `=0.11.0` | 813M / 292M downloads; released 2026-07-10; MSRV 1.85; RustCrypto [repo](https://github.com/RustCrypto/hashes), pure Rust. | Approved digest primitive. Custom code owns Merkle leaf/node framing, domain separation, ordering, encoding/versioning, per-discussion roots, and validation/quarantine policy. [crates.io](https://crates.io/crates/sha1) |
| `uuid` | `=1.29.3` (`v7`, `std`) | 1.13B / 324M downloads; released 2026-11-17; MSRV 1.89; active [repo](https://github.com/uuid-rs/uuid). | High-level UUIDv7 generation for offline/concurrent numeric-ID collision avoidance. Custom code still owns monotonic/clock policy, ID-to-record mapping, validation, and persistence migration. [crates.io](https://crates.io/crates/uuid) |
| `serde` | `=1.0.230` | 1.94B / 535M downloads; released 2026-12-08; MSRV 1.71; active [repo](https://github.com/serde-rs/serde). | Derive/data-model framework. Custom code owns persisted schema versioning, invariant checks, and canonical serialization bytes. [crates.io](https://crates.io/crates/serde) |
| `serde_json` | `=1.0.157` | 1.85B / 539M downloads; released 2026-12-07; MSRV 1.71; active [repo](https://github.com/serde-rs/json). | JSON encoding for metadata and MCP payloads. Custom code owns field semantics, compatibility rules, and strict parsing decisions. [crates.io](https://crates.io/crates/serde_json) |
| `clap` | `=4.6.10` | 1.48B / 337M downloads; released 2026-11-24; MSRV 1.85; active [repo](https://github.com/clap-rs/clap). | Argument parsing with `derive`. Custom code owns subcommands, read-only check behavior, diagnostics, ordering, and 0/1/2 status aggregation. [crates.io](https://crates.io/crates/clap) |
| `rmcp` | `=3.15.0` | 66.2M / 39.0M downloads; released 2026-12-15; MSRV 1.88; official [SDK](https://github.com/modelcontextprotocol/rust-sdk). | MCP stdio server with `server`, `transport-io`, `macros`, `schemars`. Custom code owns Teff tool schemas, authorization, mutations, and parity with editor actions. [crates.io](https://crates.io/crates/rmcp) |
| `schemars` | `=1.2.3` (`derive`, `std`) | 783M / 313M downloads; released 2026-10-12; MSRV 1.74; active [repo](https://github.com/GREsau/schemars). | JSON Schema derivation for MCP tool arguments. Custom code owns Teff request/response schema semantics, validation boundaries, and compatibility policy. [crates.io](https://crates.io/crates/schemars) |
| `tokio` | `=1.54.2` (`macros`, `rt-multi-thread`) | 1.36B / 382M downloads; released 2026-12-11; MSRV 1.85; active [repo](https://github.com/tokio-rs/tokio). | Async runtime for the MCP stdio server. Custom code owns transport lifecycle, cancellation/concurrency policy, and service interaction; no custom JSON-RPC/MCP implementation remains. [crates.io](https://crates.io/crates/tokio) |
| `atomic-write-file` | `=0.3.1` | 6.8M / 1.3M downloads; released 2026-08-11; MSRV 1.85; active [repo](https://github.com/andreacorbellini/rust-atomic-write-file), Unix/Windows/WASI, crash-test suite. | Atomic replace avoids torn writes. Custom code still owns durable ordering (`sync_all`, rename, parent-directory sync where needed), temp cleanup/recovery, and serialized writers. [crates.io](https://crates.io/crates/atomic-write-file) |
| `fs4` | `=1.1.1` | 91.2M / 24.8M downloads; released 2026-12-02; MSRV 1.75; maintained fork of stale `fs2`; pure Rust [repo](https://github.com/al8n/fs4). | Cross-platform advisory file locking for multi-process coordination. Custom code owns lock scope, stale-lock policy, and ordering with atomic replacement. [crates.io](https://crates.io/crates/fs4) |
| `tauri` | `=2.13.1` | 55.3M / 24.2M crate downloads; 2.13.1 released 2026-12-12; MSRV 1.92; active [repo](https://github.com/tauri-apps/tauri). | Approved desktop shell and IPC. Custom code owns commands, event synchronization, permission model, and the bundled ProseMirror/TypeScript editor. [crates.io](https://crates.io/crates/tauri) |
| `tauri-build` | `=2.8.1` | Released 2026-12-12 alongside Tauri; active [repo](https://github.com/tauri-apps/tauri). | Build script/configuration codegen paired with Tauri. Custom code owns capabilities, allowlists, icons, and bundle configuration. [crates.io](https://crates.io/crates/tauri-build) |

## Test and verification dependencies

| Crate | Pin | Maintenance and adoption evidence | Choice and remaining custom code |
|---|---|---|---|
| `proptest` | `=1.12.0` | 290M / 101M downloads; released 2026-10-10; MSRV 1.88; active [repo](https://github.com/proptest-rs/proptest). | Shrinking and strategies. Custom code owns document/event generators and invariant oracles (round-trip, roots, merge commutativity, CI status monotonicity). [crates.io](https://crates.io/crates/proptest) |
| `tempfile` | `=3.27.0` | 1.13B / 316M downloads; released 2026-03-11; MSRV 1.63; active [repo](https://github.com/Stebalien/tempfile). | Isolated temp directories/files for tests and test scaffolding. Custom code owns fixtures, crash/recovery simulations, and assertions. [crates.io](https://crates.io/crates/tempfile) |
| `assert_cmd` | `=2.2.2` | 107M / 23.2M downloads; released 2026-05-11; MSRV 1.85; active [repo](https://github.com/assert-rs/assert_cmd). | Runs the compiled CLI and checks output/status. Custom code owns CLI integration cases, byte-preservation snapshots, and exit-code matrices. [crates.io](https://crates.io/crates/assert_cmd) |
| `libfuzzer-sys` | `=0.4.13` | 91.4M / 27.5M downloads; released 2026-06-04; no crate-declared MSRV (workspace MSRV 1.92); active [repo](https://github.com/rust-fuzz/libfuzzer) (last push 2026-06-04). | libFuzzer harness bindings for the separate `fuzz/` workspace. Custom code owns targets, seeds, invariants, and deterministic cargo-fuzz regression tests. [crates.io](https://crates.io/crates/libfuzzer-sys) |

## Frontend package pins (`crates/teff-desktop/ui/package.json`)

All packages are exact-pinned in `package.json`; maintenance evidence below is
from npm registry metadata and weekly downloads on 2026-12-16. Every listed
pin equals the current `latest` tag.

| Package | Pin | Evidence | Role and remaining custom code |
|---|---|---|---|
| `@tauri-apps/api` | `2.13.0` | Published 2026-11-28; 5.30M weekly downloads; part of active [Tauri](https://github.com/tauri-apps/tauri). | Frontend IPC bindings. Custom code owns command wrappers, event schema, capability allowlists, and service result mapping. [npm](https://www.npmjs.com/package/@tauri-apps/api/v/2.13.0) |
| `@tauri-apps/cli` | `2.13.1` | Published 2026-12-12; 5.12M weekly downloads; active [Tauri](https://github.com/tauri-apps/tauri). | Desktop dev/build CLI. Custom code owns Tauri configuration, permissions/capabilities, icons, and bundle hooks. [npm](https://www.npmjs.com/package/@tauri-apps/cli/v/2.13.1) |
| `prosemirror-commands` | `1.7.2` | Published 2026-08-05; 46.6M weekly downloads; active [ProseMirror](https://prosemirror.net/). | Editing commands. Custom code owns Teff-specific command gating and review/selection rules. [npm](https://www.npmjs.com/package/prosemirror-commands/v/1.7.2) |
| `prosemirror-history` | `1.5.3` | Published 2026-12-04; 46.7M weekly downloads; active [ProseMirror](https://prosemirror.net/). | Undo/redo history. Custom code owns boundary policy around external/service-driven document replacements. [npm](https://www.npmjs.com/package/prosemirror-history/v/1.5.3) |
| `prosemirror-keymap` | `1.2.3` | Published 2025-05-04; 46.0M weekly downloads; active [ProseMirror](https://prosemirror.net/). | Keyboard shortcut binding. Custom code owns Teff shortcut map and conflict behavior. [npm](https://www.npmjs.com/package/prosemirror-keymap/v/1.2.3) |
| `prosemirror-markdown` | `1.14.2` | Published 2026-12-14; 12.5M weekly downloads; active [ProseMirror](https://prosemirror.net/) / [source](https://code.haverbeke.berlin/prosemirror/prosemirror-markdown). | Markdown parser/serializer for rendered WYSIWYG mode. Custom code owns Teff lossless raw-byte mapping, marker/footnote metadata preservation, round-trip conflict policy, and desync handling. [npm](https://www.npmjs.com/package/prosemirror-markdown/v/1.14.2) |
| `prosemirror-schema-list` | `1.6.1` | Published 2026-11-19; 44.9M weekly downloads; active [ProseMirror](https://prosemirror.net/) / [source](https://code.haverbeke.berlin/prosemirror/prosemirror-schema-list). | List schema/commands for rendered WYSIWYG editing. Custom code owns Teff list/block mapping to Markdown byte spans, protected-range validation, and conflict/selection preservation. [npm](https://www.npmjs.com/package/prosemirror-schema-list/v/1.6.1) |
| `prosemirror-model` | `1.25.13` | Published 2026-11-08; 49.1M weekly downloads; active [ProseMirror](https://prosemirror.net/). | Document/schema model. Custom code owns Teff Markdown schema, marker/comment anchor attributes, and byte-offset mapping. [npm](https://www.npmjs.com/package/prosemirror-model/v/1.25.13) |
| `prosemirror-state` | `1.4.4` | Published 2025-10-23; 46.4M weekly downloads; active [ProseMirror](https://prosemirror.net/). | Editor state/transactions. Custom code owns Teff transaction metadata, dirty tracking, and service synchronization. [npm](https://www.npmjs.com/package/prosemirror-state/v/1.4.4) |
| `prosemirror-transform` | `1.13.0` | Published 2026-12-12; 48.7M weekly downloads; active [ProseMirror](https://prosemirror.net/). | Step/transform machinery. Custom code owns suggestion application, anchor rebasing, and protected-range validation. [npm](https://www.npmjs.com/package/prosemirror-transform/v/1.13.0) |
| `prosemirror-view` | `1.44.4` | Published 2026-12-14; 48.5M weekly downloads; active [ProseMirror](https://prosemirror.net/). | DOM view and selection/IME interaction. Custom code owns decorations, comment/suggestion rendering, and accessibility behavior. [npm](https://www.npmjs.com/package/prosemirror-view/v/1.44.4) |
| `typescript` | `7.0.2` | Published 2026-07-08; 493M weekly downloads; active [repo](https://github.com/microsoft/TypeScript). | Type checking (`tsc --noEmit`). Custom code owns UI types and service/IPC contracts. [npm](https://www.npmjs.com/package/typescript/v/7.0.2) |
| `vite` | `8.4.4` | Published 2026-12-15; 320M weekly downloads; active [repo](https://github.com/vitejs/vite). | Frontend dev server and bundling. Custom code owns Vite configuration, Tauri-compatible build output, and assets. [npm](https://www.npmjs.com/package/vite/v/8.4.4) |
| `vitest` | `5.1.2` | Published 2026-11-25; 210M weekly downloads; active [repo](https://github.com/vitest-dev/vitest). | UI unit/integration test runner. Custom code owns editor fixtures, DOM/service simulation, and scenario tests. [npm](https://www.npmjs.com/package/vitest/v/5.1.2) |

## Tauri Linux system packages (Nix devshell)

These packages are added by `flake-file.nix` only when
`pkgs.stdenv.hostPlatform.isLinux`, alongside `pkg-config`, for the verified Tauri desktop
build. Versions are from the locked `nixpkgs` revision; `flake.nix` is
regenerated only with `nix run .#write-flake`.

| Nix attribute | Locked version | Evidence | Role and remaining custom code |
|---|---|---|---|
| `dbus` | `1.16.4` | Active [D-Bus](https://www.freedesktop.org/wiki/Software/dbus/); required by Tauri/Linux desktop dependencies. | Provides `dbus-1.pc` and development headers for pkg-config. Custom code owns desktop session/IPC policy. |
| `gtk3` | `3.24.52` | Active [GTK](https://www.gtk.org/) / [source](https://gitlab.gnome.org/GNOME/gtk); required by Tauri's Linux webview stack. | Native GTK 3 headers/libraries for pkg-config discovery. Custom code owns Tauri window/menu/permission integration. |
| `webkitgtk_4_1` | `2.54.3` | Active [WebKitGTK](https://webkitgtk.org/); Tauri Linux WebView backend. | WebKitGTK 4.1 development files. Custom code owns UI/editor compatibility and WebView-specific behavior. |
| `libsoup_3` | `3.8.1` | Active [libsoup](https://gitlab.gnome.org/GNOME/libsoup); WebKitGTK HTTP dependency. | Transitively required headers/libraries for pkg-config. Custom code owns any HTTP/IPC policy in the desktop app. |
| `librsvg` | `2.63.4` | Active [librsvg](https://gitlab.gnome.org/GNOME/librsvg); SVG rendering required by the Tauri Linux dev/runtime stack. | Provides SVG/rsvg runtime tools and libraries. Custom code owns icon/SVG asset pipeline and Tauri resource configuration. |
| `xz` | `5.8.4` | Active [XZ Utils](https://tukaani.org/xz/); required by Tauri Linux development/runtime tooling. | Provides XZ/LZMA tools and libraries used by the desktop build/runtime stack. Custom code owns packaging/artifact compression policy. |

## Fuzzing scope and verification posture

The `fuzz/` workspace pins `libfuzzer-sys = 0.4.13` and `tempfile = 3.27.0`
(separate from root `[workspace.dependencies]`, with `publish = false`).
Targets cover `format_parse`, `fixture_mutation`, `service_external`,
`merge_triple`, and `core_history`.

The Nix Rust toolchain does not provide AddressSanitizer support, so smoke runs
used `cargo-fuzz` with `--sanitizer none` and `RUSTC_BOOTSTRAP=1`. These smoke
runs are not the checked proof. Deterministic cargo-fuzz regression tests
remain the checked proof; fuzz harnesses additionally explore parser,
fixed-point, service-filesystem, triple-merge, and history-union invariants.
Custom code owns corpus/seed management, crash minimization, sanitizer policy
for supported toolchains, and triage.

## Other approved tool choices

- System `git` CLI is invoked rather than linking a Git library; hooks, credentials, signing, and history behavior remain external. Custom Rust code owns subprocess wrappers, argument safety, and refusal/preview policy.
- ProseMirror and TypeScript are bundled desktop UI assets; Tauri does not provide editor semantics. Anchoring, transactions, suggestion rendering, and Markdown synchronization remain application code.

## Workspace policy

- `fs2` is intentionally not used: its last crates.io release was 0.4.3 on 2018-01-06; `fs4` is the maintained fork. `fs4` locks are advisory and do not replace atomic writes.
- `libfuzzer-sys` is confined to the separate `fuzz/` workspace; `cargo-fuzz` or `afl` are not root workspace dependencies.

## What Teff implements

Libraries supply the underlying operations. Teff defines the rules that connect
them across the [workspace crates](architecture.md#workspace-and-crate-boundaries):

- The Markdown and XML codec preserves the original bytes, including malformed regions.
- Each discussion has its own Merkle leaf format, schema binding, and quarantine rules.
- The review history ties decisions to exact proposal versions and defines conflicts and supersession.
- The system Git adapter and three-way merge preserve concurrent review histories.
- The editor maps selections and edits to Markdown bytes and keeps the review display in sync.
