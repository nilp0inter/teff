# Teff

Teff is an offline, local-first review tool for Markdown repositories. It stores comments, proposals, decisions, and integrity data in Markdown footnotes. Teff does not require a server. Git provides commit history and signatures.

## Architecture and crate boundaries

The repository is a Rust workspace with a bundled TypeScript editor UI.

- `teff-merkle`: SHA-1 digest and domain-separated Merkle tree primitives.
- `teff-core`: Pure review domain. It contains UUIDv7 IDs, anchors, findings, proposals, decisions, histories, merge rules, quarantine logic, validation outcomes, and CI status aggregation. It performs no parsing, Git, UI, MCP, or filesystem work.
- `teff-format`: Lossless Markdown footnote and XML codec. It maps raw bytes to core records and keeps malformed regions as quarantined bytes.
- `teff-git`: Typed adapter around the system Git command.
- `teff-merge`: Pure semantic three-way merge for Teff documents.
- `teff-service`: Shared application boundary for the CLI, MCP server, and desktop app. It owns file locking, atomic writes, persistence, and operations.
- `teff-cli`: Read-only `teff check` command-line interface.
- `teff-mcp`: Offline Model Context Protocol server over standard input and output.
- `teff-desktop`: Tauri desktop shell with a bundled ProseMirror and TypeScript editor.
- `teff-scenarios`: Black-box functional scenario suite.

The `fuzz/` directory is a separate fuzz workspace.

## Document format

Teff uses a Markdown footnote marker and a footnote definition. The definition starts with human-readable text. Hidden XML metadata follows in an indented `<details>` block. The example below is the exact content of `crates/teff-format/tests/fixtures/valid.md`.

```markdown
First claim[^teff-0190a5e0-0000-7000-8000-0000000000b2]. Café[^teff-0190a5e0-0000-7000-8000-0000000000a1].

[^teff-0190a5e0-0000-7000-8000-0000000000a1]: Summary for **A1**: keep Café wording.

    <details>
    <summary>Teff metadata</summary>
    <teff-review version="1" root="7071d417213b881053289591cff382ec7c672cc4"><teff-anchor occurrence="0190a5e0-0000-7000-8000-0000000000c1" bytes="5" sha1="7d640861339732865c0b8115ba34f943e54fd3d4"></teff-anchor><teff-event id="0190a5e0-0000-7000-8000-0000000000e1" kind="comment" actor="alice" text="Keep the Café wording."></teff-event><teff-event id="0190a5e0-0000-7000-8000-0000000000e2" kind="state" value="open"></teff-event><teff-event id="0190a5e0-0000-7000-8000-0000000000e3" kind="propose" version="0190a5e0-0000-7000-8000-0000000000f1" revision="3" bytes="5" sha1="7d640861339732865c0b8115ba34f943e54fd3d4" replacement="Keep **Café** wording."></teff-event></teff-review>
    </details>

[^teff-0190a5e0-0000-7000-8000-0000000000b2]: Summary for B2: verify **claim**.

    <details>
    <summary>Teff metadata</summary>
    <teff-review version="1" root="a8e1aa52af3571faa3154edde8ac6b627f394366"><teff-anchor occurrence="0190a5e0-0000-7000-8000-0000000000c2" bytes="11" sha1="bb11a5402a342bbb523771f675af302e79feb5a6"></teff-anchor><teff-event id="0190a5e0-0000-7000-8000-0000000000e4" kind="comment" actor="bob" text="Verify the claim."></teff-event><teff-event id="0190a5e0-0000-7000-8000-0000000000e5" kind="flag" reason="needs review"></teff-event></teff-review>
    </details>
```

### Integrity boundaries

- Body B removes all Teff markers and whole Teff footnotes, including summaries. It keeps ordinary Markdown and ordinary footnotes. Teff does not normalize rendered Markdown.
- A selection is the UTF-8 fragment `B[end−n:end]`. The marker endpoint is captured when body B is computed. The anchor stores the byte length and SHA-1 digest of that fragment.
- The public view shows the marker and human-readable summary. It hides machine metadata.
- Each discussion has one unsigned SHA-1 Merkle root. The canonical leaves bind schema `teff-review` version 1, discussion UUIDv7, summary, occurrence UUIDv7 with anchor byte length and fragment SHA-1, and each event in caller order. The root excludes the absolute marker endpoint.
- Ordinary Markdown edits outside a selection are valid. A target change with intact metadata is desynchronization. Broken metadata or failed roots are corruption.
- External edits never rewrite stored expectations. A current-file check cannot detect removal of a complete marker-footnote pair. Trusted earlier Git history is necessary for that check.

## Approved decisions (D1–D13)

- **D1:** Body B removes Teff elements at parse time and captures marker positions. Anchors bind only fragment length and digest. SHA-1 covers the fragment, not the full body.
- **D2a:** Each footnote shows human-readable text first and hidden metadata later. Public view keeps markers and summaries and hides all metadata.
- **D3a:** One footnote serves each independent discussion. Discussion status is separate from proposal decisions. Decisions include accept, reject, and withdraw.
- **D4a:** Resolve keeps the marker and history. Publication cleanup is explicit. A concurrent unseen reply reopens the discussion.
- **D5d:** An accepted effect supersedes incompatible pending alternatives for the same occurrence by derivation, not rejection. Independent incompatible acceptances remain explicit conflicts with no automatic winner. Identical same-target effects apply once and keep contributors. Unexplained target changes cause desync and keep overlapping comments.
- **D6:** Git signs the commit snapshot. Teff embeds no signatures. A Git signature does not prove who authored each review or that the author used Teff.
- **D7:** Editor and MCP use the same validated operations. Ordinary external Markdown edits are allowed. A stale selection blocks application, not reading. A Git signature cannot make invalid metadata valid.
- **D8:** Each discussion has one unsigned Merkle root. No shared Teff root exists. Changes update only affected discussions. Any writer can recompute an unkeyed root.
- **D9b:** Quarantine checks before mutation. Teff preserves corrupt bytes, allows edits that leave them intact, and blocks commits of the affected document until explicit recovery. Ambiguous boundaries disable ordinary writes. Desync is not corruption and does not block commits. Recovery has no default mode and requires a non-empty actor, a non-empty reason, and the current content token.
- **D10:** `teff check [--strict] <file.md>...` validates local files offline. It uses the same integrity checks as the editor and MCP. It never writes, repairs, signs, or commits. Open threads and pending suggestions pass. Exit code 0 means pass, 1 means invalid metadata, and 2 means unreadable input or no paths. `--strict` turns desync warnings into failures.
- **D11:** The project uses SHA-1 for fragment digests and Merkle roots.
- **D12:** Teff uses the system Git command instead of a linked Git library.
- **D13b:** The desktop application uses Tauri with a bundled ProseMirror and TypeScript editor.

## Explicit recovery

Recovery is explicit and has no default mode. Every recovery request requires the current content token and non-empty actor and reason values.

- `restore_from_commit{commit}` validates historical bytes and overwrites the document.
- `remove_discussion{discussion_id}` requires unambiguous spans and a clean result.
- `accept_current_bytes{discussion_id}` appends a `recover` audit event and recomputes the root.

Recovery is covered by `model/Recovery.lean`, service tests, the MCP tool `recover_document`, and desktop recovery controls.

## Unsettled policies

- **Cleanup versus concurrent reply:** Publication cleanup is not implemented. The core returns a typed refusal for this unsettled case.
- **Opposed verdicts:** Conflicting accept, reject, or withdraw decisions on one version are explicit opposed verdicts. Teff selects no winner and does not apply the proposal.
- **Partial overlap:** Application across partially overlapping or nested selections is refused. Preservation of both discussions remains enforced.

## Threat model limits

- SHA-1 is used by request under D11. SHA-1 is not collision-resistant against a determined attacker. Unkeyed discussion roots can be recomputed by any writer.
- Git signing identity, key trust, and signature policy are external. A valid Git signature binds a snapshot, not each review action.
- Teff embeds no standalone signatures, so document bytes alone cannot attribute individual actions to an actor.
- A current-file check cannot prove that nobody deleted a complete marker-footnote pair. Use a trusted earlier Git snapshot or history to expose that deletion.
- Ordinary edits and remove or accept recovery treat ambiguous marker boundaries as read-only. Teff does not guess a marker or footnote repair.

## Build and run from the Nix devshell

The devshell provides Rust, Cargo, Node.js, pnpm, Tauri system libraries, `dbus`, `xz`, and `librsvg` on Linux.

```bash
nix develop
```

Build the workspace, CLI, and MCP server:

```bash
cargo build --workspace
```

Run the read-only CI check:

```bash
cargo run -p teff-cli -- check [--strict] path/to/file.md
```

Run the MCP stdio server:

```bash
cargo run -p teff-mcp
```

The MCP server uses standard input and output. It opens no network port.

Install frontend dependencies from the repository root:

```bash
cd crates/teff-desktop/ui && pnpm install --frozen-lockfile
cd ../
```

Run the desktop app from the Tauri crate root `crates/teff-desktop`:

```bash
ui/node_modules/.bin/tauri dev
```

Build the desktop bundle from the same directory:

```bash
ui/node_modules/.bin/tauri build
```

Tauri runs `pnpm dev` and `pnpm build` from `ui/` through `beforeDevCommand` and `beforeBuildCommand` in `tauri.conf.json`.

`flake.nix` is generated from `flake-file.nix`. Regenerate it with `nix run .#write-flake` after a devshell change.

## Dependencies

All versions are pinned exactly in root `Cargo.toml`. Crates inherit them with `workspace = true`. The project uses maintained primitives for Markdown parsing, XML, SHA-1, UUIDv7, JSON, CLI arguments, MCP, atomic writes, file locks, Tauri, ProseMirror, TypeScript, Vite, Vitest, proptest, and fuzzing. See [docs/DEPENDENCIES.md](docs/DEPENDENCIES.md) for pins and adoption evidence.

Teff keeps these project-owned components because generic libraries do not provide the required Teff semantics:

- Lossless Markdown footnote and XML codec with raw-byte preservation.
- Per-discussion Merkle leaf framing, schema binding, and quarantine rules.
- Review history, exact-version decisions, conflict, supersession, and merge algebra.
- System Git adapter and Teff-specific three-way reconciliation.
- Editor synchronization and Teff review workflows.

## Verification

Observed results:

- All five Lean 4 model files (`model/Integrity.lean`, `model/Merkle.lean`, `model/Recovery.lean`, `model/Review.lean`, `model/Selection.lean`) exited 0.
- `cargo fmt --all -- --check` passed.
- `cargo clippy --workspace --all-targets -- -D warnings` passed.
- `cargo test --workspace` passed with 196 tests.
- Frontend `pnpm typecheck`, `pnpm test`, and `pnpm build` passed. The test run reported 54 passed tests.
- Fuzz regression tests passed with 8 tests.
- Clean-copy checks passed for `pnpm install --frozen-lockfile`, `pnpm build`, and `cargo check --workspace` after adding `dbus`, `xz`, and `librsvg` to the devshell.

## Status

No commit has been created. The current preview app is running.
