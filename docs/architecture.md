# Teff architecture

Teff is an offline, local-first review tool for Markdown repositories. Review
comments, proposal versions, decisions, and integrity data live in Markdown
footnotes. Raw file bytes are authoritative. Git supplies commit history and
commit signatures; Teff embeds no signatures. The MCP server uses stdio and
opens no network port; the desktop dev shell uses the local Vite URL configured
in `tauri.conf.json`.

## Workspace and crate boundaries

The root `Cargo.toml` is a Rust workspace over `crates/*`, with exact pins in
`[workspace.dependencies]`. Workspace crates use edition 2024 and Rust 1.92;
`teff-git` is a standalone edition 2021 crate with no Rust dependencies. The
`fuzz/` directory is a separate workspace.

| Crate | Direct internal dependencies | Responsibility |
|---|---|---|
| `teff-merkle` | none | `Sha1Digest`, raw SHA-1, leaf/node domain separation, Merkle root and verification. |
| `teff-core` | `teff-merkle` | Pure review domain: UUIDv7 IDs, anchors and guarded splice, document state, records, validation/quarantine, review histories, supersession/conflict, CI aggregation, per-discussion leaf framing. No parsing, filesystem, Git, UI, or MCP I/O. |
| `teff-format` | `teff-core` | Lossless Markdown footnote/XML codec. Maps raw bytes to `ParsedDiscussion` records, preserves raw bytes and malformed regions, encodes canonical documents, exposes format-level recovery primitives. |
| `teff-merge` | `teff-core`, `teff-format` | Pure semantic three-way merge and explicit conflict resolution for Teff documents. |
| `teff-git` | none (runs system `git`) | Typed subprocess adapter for repository discovery, status, staging, signed commits, fetches, merges, push, signature inspection, and history reads. Owns no Teff semantics and resolves no content conflicts. |
| `teff-service` | `teff-core`, `teff-format`, `teff-git`, `teff-merge` | Shared application boundary for CLI, MCP, and desktop. Owns advisory locking, content-token checks, atomic writes, document operations, recovery, checks, Git workflows, and semantic merge orchestration. |
| `teff-cli` | `teff-service` | Read-only `teff check [--strict] <path>...` command. |
| `teff-mcp` | `teff-service` | Offline MCP server over standard input/output, exposing Teff operations as tools. |
| `teff-desktop` | `teff-service`, `teff-git` | Tauri IPC commands plus bundled ProseMirror/TypeScript editor, review panel, Git panel, and recovery UI. |
| `teff-scenarios` | dev dependencies on all modeling crates | Black-box functional scenarios over temporary files and signed temporary Git repositories. |

Dependency flow is one-way: `teff-merkle` ← `teff-core` ← `teff-format` ←
`teff-merge`; `teff-service` sits above all four; `teff-cli`, `teff-mcp`, and
`teff-desktop` sit above `teff-service`. `teff-format` re-exports shared leaf
and digest helpers from `teff-core`/`teff-merkle`. Adapters never write Teff
metadata or parse XML directly.

## Core document and service flow

1. `teff-service::document::LoadedDocument::load` reads raw bytes into
   `teff_format::Document::parse`. The format layer keeps `raw`, computes body
   projection `B`, markers, `ParsedDiscussion` records, diagnostics, and
   quarantine spans.
2. `LoadedDocument` maps format records into a `teff_core::History` and builds a
   `teff_core::State`/`Document` (`Parsed { body, records, structure_ok }` or
   `Ambiguous { raw }`). Each mapping starts the in-memory core state at
   `Revision::ZERO`; the cross-process concurrency guard is the
   `ContentToken`, a lowercase SHA-1 hex digest of the exact raw file bytes.
3. A mutation is a `LoadedDocument::prepare_*` method that validates the
   request, builds canonical replacement bytes, and checks the transition with
   `validate_transition` (reparse, compare diagnostic signatures and quarantine
   counts, preserve quarantined byte slices).
4. `DocumentSession::mutate` wraps this in an advisory lock, checks the supplied
   `ContentToken` against the freshly read bytes, loads, prepares, calls
   `atomic_write`, reloads, and returns a serializable `DocumentView`.
5. `TeffService` re-exports this session and facade operations for document
   reads/mutations, checks, recovery, Git workflows, and semantic merge.

Adapters (`teff-cli`, `teff-mcp`, `teff-desktop` commands) call these shared
operations rather than implementing separate domain rules. `check` and read-only
`open`/`reload` never write; `git_status` is read-only.

## Persistence and atomic behavior

- **Advisory lock.** `teff_service::lock::DocumentLock::try_acquire` canonicalizes
  the document path, creates a lock file in the OS temporary directory named
  `teff-service-<sha1-of-canonical-path>.lock`, and takes an exclusive `fs4` file
  lock. The lock lives outside the work tree, so replacing the document inode
  does not invalidate it. The lock is advisory and scoped to one path.
- **Optimistic concurrency.** Every document mutation requires the current
  `ContentToken`. A mismatch returns `ServiceError::StaleContentToken` before
  any preparation or write. `mutate` writes only after preparation succeeds.
- **Atomic replacement.** `atomic_write` uses `AtomicWriteFile`, writes all
  bytes, commits the replacement, and syncs the parent directory on Unix. If
  the write or directory sync fails, the error propagates and the original file
  bytes are left in place.
- **No silent repair.** `validate_transition` rejects a mutation that
  introduces diagnostics/quarantine into a clean document, changes the existing
  diagnostic set, changes quarantine count, or removes quarantined bytes.
- **Git operations.** All Teff Git writes require branch `main`, fixed argument
  lists, and explicit HEAD/content-token guards. `teff-git` never resolves
  content conflicts itself. Semantic merge writes merged documents atomically,
  stages them, and creates a signed merge commit through `git commit -S`; a
  failure aborts an in-progress merge.

## Shared service boundary

`TeffService` exposes:

- document operations: `open_document`, `reload_document`, `add_comment`,
  `reply`, `reopen`, `resolve`, `suggest`, `add_suggestion`, `reattach`,
  `decide`, `apply_accepted`, `direct_edit`;
- validation: `check_paths`;
- recovery: `recover_document`;
- Git: `git_status`, `git_commit_signed`, `git_fetch_merge_main`,
  `git_push_main`, `semantic_merge`, `resolve_semantic_conflicts`.

`DocumentView` carries path, content token, core revision, raw byte count, body,
public Markdown, validity/staleness/ambiguity/structure flags, outcome,
quarantine view, diagnostics, discussion views, and conflicts. `EventView`
preserves raw event attributes alongside decoded fields. Request/response types
live in `teff-service::types` and are serialized with serde.

Core domain refusals are typed (`DomainError::Refused(RefusalReason)` or
`DomainError::Unsettled(UnsettledPolicy)`). Service errors add I/O, lock, stale
token/head/document/remote, dirty worktree, quarantine overlap, recovery,
validation, codec, history, and Git failure codes.

## Adapters

### CLI

`teff-cli` exposes only `check [--strict] <PATH>...` through `clap`. It calls
`TeffService::check_paths`, prints each file status and diagnostics sorted by
span/kind/severity/discussion/message, and maps `CheckReport.code` (0 ok, 1
invalid, 2 unreadable) to the process exit code. It never writes, repairs, signs,
or commits. Missing paths and unreadable files produce code 2.

### MCP server

`teff-mcp` runs `rmcp` over stdio (`crates/teff-mcp/src/main.rs`), with no
network port. `TeffMcpServer` exposes 20 tools: `open`, `reload`, `check`,
`add_comment`, `add_suggestion`, `reply`, `suggest_revision`, `reattach`,
`decide`, `resolve`, `reopen`, `apply_accepted`, `direct_edit`,
`recover_document`, `git_status`, `git_commit_signed`, `git_fetch_merge`,
`git_push`, `semantic_merge`, and `resolve_semantic_conflicts`.

Input models in `params.rs` use schemars for JSON Schema generation. The adapter
validates path shape, content tokens, commit SHAs, UUIDv7 IDs, actor labels,
recovery reasons, and complete semantic plans before calling `teff-service`.
Success and errors are structured tool results; failures use
`ToolError { code, message, details? }` encoded under `structuredContent.error`.
MCP annotations mark read-only tools and open-world Git tools. `actor` is a
caller-supplied attribution label, not an authenticated identity.

### Desktop application

`teff-desktop` is a Tauri shell. `src/commands.rs` exposes thin IPC commands
for the same service operations plus `git_repo_root` (via `teff-git::Git::open`),
`git_commit_signed`, `git_fetch_merge_main`, `git_push_main`, `semantic_merge`,
and `resolve_semantic_conflicts`. `src/lib.rs` registers those commands.

The bundled UI in `crates/teff-desktop/ui` uses TypeScript, Vite, Vitest, and
ProseMirror:

- `api/backend.ts` defines `TeffBackend` and `createTauriBackend`; `api/types.ts`
  mirrors service JSON types.
- `app.ts` (`TeffApp`) coordinates document open/reload, body editing, mode
  tabs (rendered/source/public), selection state, review actions, Git actions,
  recovery, semantic merge conflict resolution, and notices.
- `editor/editor.ts` (`TeffEditor`) edits body `B` in two modes: `rendered`
  (ProseMirror CommonMark via `prosemirror-markdown`) and `source` (single
  textblock preserving body bytes). `editor/rendered.ts` builds a deterministic
  rendered-to-source mapping and converts rendered edits to source edits.
  `editor/edits.ts` computes ordered non-overlapping UTF-8 byte edits while
  avoiding UTF-16 surrogate splits. `editor/offsets.ts` converts between JS
  UTF-16 offsets, Teff UTF-8 byte offsets, and ProseMirror positions, and checks
  anchor ranges and UTF-8 boundaries. `editor/decorations.ts` renders discussion
  ranges, suggestion ranges, pins, and Markdown styling, marking unresolved or
  desynchronized anchors.
- `ui/reviewPanel.ts` displays thread/proposal state, actions, quarantine, and
  recovery controls; `ui/recoveryForm.ts` builds explicit recovery requests and
  rejects missing mode/actor/reason; `ui/gitPanel.ts` drives status, signed
  commits, fetch/merge/push, and semantic conflict plans; `ui/semanticPlan.ts`
  validates complete path-keyed conflict plans.
- `tauri.conf.json` serves the bundled `ui/dist` (dev URL
  `http://127.0.0.1:1420`) with a restrictive CSP and no server component.

### Scenarios and fuzzing

`teff-scenarios` exercises the published service/domain APIs against temporary
documents and signed temporary Git repositories, mapping catalog scenarios in
`model/FUNCTIONAL_SCENARIOS.md` to tests. `fuzz/` contains libFuzzer targets and
deterministic regression tests over parser, mutation, service, merge, and
history invariants.

## Approved decision boundaries

### Document format and integrity

- **D1:** The parser removes Teff markers and footnotes from body `B` but keeps
  ordinary Markdown and footnotes. It records each marker endpoint. Anchors
  store only the selected byte count and fragment SHA-1, not the absolute position.
- **D2a:** Each [footnote](format.md#canonical-layout) starts with a readable
  summary. The public view keeps markers and summaries but hides XML metadata.
- **D8:** Each discussion has one unsigned Merkle root. There is no shared
  root. A change affects only the roots of the discussions it modifies.
- **D11:** Fragment digests and Merkle roots use SHA-1. Any writer can
  recompute a root. See [threat model limits](integrity.md#limitations-and-threat-model).

### Review and merge

- **D3a:** Each independent discussion has one footnote. Discussion status
  is separate from the decision to accept, reject, or withdraw a proposal.
- **D4a:** Resolution keeps the marker and history. A concurrent reply that the
  reviewer did not see reopens the discussion. Teff does not remove resolved
  discussions automatically. See [publication and overlap limits](merge-semantics.md#unsettled-policies-and-limits).
- **D5d:** An accepted change supersedes incompatible pending alternatives
  for the same occurrence without a rejection. Independent incompatible
  acceptances remain explicit conflicts. Teff applies identical changes to the
  same target once and retains all contributors. An unexplained target change
  causes desynchronization but preserves overlapping comments.

### Validation and recovery

- **D7:** The editor and MCP server use the same validated operations.
  External Markdown edits are valid. A stale selection blocks application of
  a suggestion, not access to the discussion. Git signatures do not override validation.
- **D9b:** Before each write, Teff checks the [quarantine rules](integrity.md#quarantine-semantics-and-edit-barriers).
  Edits must preserve corrupt bytes. Ambiguous boundaries block ordinary writes.
  Corruption blocks commits until [explicit recovery](recovery.md), but
  desynchronization does not. Recovery has no default mode. It requires the
  current content token, a nonempty actor, and a nonempty reason.
- **D10:** The [offline checker](cli.md) uses the same integrity rules.
  It never writes, repairs, signs, or commits. Open discussions and pending
  suggestions pass. Exit codes are `0` for success, `1` for invalid metadata,
  and `2` for unreadable input or no paths. `--strict` treats desynchronization
  as a failure.

### Git and desktop

- **D6:** Git signs a commit snapshot. Teff embeds no signatures.
  A signature does not identify each reviewer or prove that the author used Teff.
- **D12:** Teff uses the [system Git command](git-workflow.md) instead of a linked library.
- **D13b:** The desktop app uses Tauri and a bundled TypeScript editor with ProseMirror.
