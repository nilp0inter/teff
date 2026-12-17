# Teff MCP server

`teff-mcp` is an offline Model Context Protocol server built from
`crates/teff-mcp`. It exposes the same validated operations as the CLI and the
desktop editor through `teff-service`. No MCP tool edits raw Teff metadata
directly.

## Setup and transport

Build the workspace or the crate:

```bash
cargo build --workspace
# or
cargo build -p teff-mcp
```

Run the server from the repository devshell:

```bash
cargo run -p teff-mcp
```

The compiled binary is `target/debug/teff-mcp` (or `target/release/teff-mcp`).
Configure an MCP client to launch the absolute path of that binary as a stdio
server with no arguments.

- **Transport:** standard input and standard output only, using the MCP stdio
  transport from `rmcp`. Messages are newline-delimited JSON-RPC 2.0. The server
  exposes the MCP `tools` capability (`initialize`, `notifications/initialized`,
  `tools/list`, `tools/call`).
- **No network listener:** the server opens no TCP or HTTP port and has no
  SSE/HTTP transport.
- **No options or configuration:** the binary defines no command-line options
  or flags and reads no configuration files or Teff-specific environment
  variables.
- **Process lifetime:** the server runs until standard input closes, then exits
  `0`. Startup, serve, or wait errors print `teff-mcp: <message>` to stderr and
  exit `1`.
- **Server name:** `teff-mcp`. The server instructions state that document
  mutations require the latest content token, Git mutations require expected
  HEAD guards, `actor` is a caller-supplied attribution label rather than an
  authenticated identity, and no separate agent identity or human approval step
  is required.

The stdio integration test in `crates/teff-mcp/tests/stdio.rs` initializes with
protocol version `2025-11-25`, lists tools, and calls `open`.

## Input conventions

The MCP adapter validates inputs before calling `teff-service`. Violations
return a tool error with code `invalid_input`.

| Input | Rule |
|---|---|
| `path`, `repo_path`, `paths[]` | Absolute path, non-empty, no NUL bytes, and no `.` or `..` components. Existence is not required by the adapter. For `git_status`, `repo_path` may be any location inside the Git repository. |
| Document path in commits, merges, and plans | Normalized repository-relative path: non-empty, no NUL bytes, not absolute, no trailing `/`, and only normal path components (no `.` or `..`). |
| `content_token` | Exactly 40 lowercase hexadecimal characters: the SHA-1 digest of the document's exact raw bytes. Always use the token from the latest `open`, `reload`, or mutation result. |
| `expected_head`, `expected_theirs`, `mode.commit` | Exactly 40 lowercase hexadecimal characters (full Git commit SHA). |
| `discussion_id`, `version_id`, `seen_versions[]`, plan `discussion_id` | Canonical lowercase hyphenated UUIDv7 with the RFC 4122 variant. |
| `actor` | Non-empty after trimming whitespace. It is stored as attribution in events and receipts, not authenticated. |
| `reason` | Required for `reattach` and `recover_document`; must be non-empty after trimming. |
| `start`, `end` | Byte offsets in the document body (`DocumentView.body`). `start` is inclusive and `end` is exclusive. Ranges must satisfy `start <= end`, lie within the body, and use UTF-8 boundaries. |
| `decision` | `accept`, `reject`, or `withdraw` (snake_case). |
| Merge choices (`body` and `discussions`) | `base`, `ours`, `theirs`, or `delete` (snake_case). |
| `strict` | Boolean, defaults to `false` when omitted. |
| `reason` on suggestions | Optional string, defaults to empty. |
| `seen_versions` | Optional array of UUIDv7 strings, defaults to empty. |

Document mutation tools (`add_comment`, `add_suggestion`, `reply`,
`suggest_revision`, `reattach`, `decide`, `resolve`, `reopen`,
`apply_accepted`, `direct_edit`, `recover_document`) require the current
content token. `add_comment`, `add_suggestion`, `reply`, `suggest_revision`,
`reattach`, `decide`, `resolve`, `reopen`, and `recover_document` also require a
non-empty `actor`. `apply_accepted` and `direct_edit` do not take `actor`.
`open` and `reload` are read-only and return the token to use later.

## Result and error envelope

A successful tool call returns `isError: false` with the service result encoded
as JSON in `structuredContent`.

A tool failure returns `isError: true` with this structured envelope:

```json
{
  "error": {
    "code": "stale_content_token",
    "message": "stale content token: expected <expected>, actual <actual>",
    "details": { "expected": "<expected>", "actual": "<actual>" }
  }
}
```

`details` is present only for errors that carry structured data. The adapter
produces `invalid_input` for schema-adjacent validation it performs itself.
Service errors use the codes from `teff_service::ServiceError`:

| Error code | Meaning | `details` |
|---|---|---|
| `invalid_input` | Malformed argument value or refused request shape (for example relative path, bad token/UUID/SHA, empty `paths`, empty actor/reason, empty edit list, ambiguous body range). | None |
| `io_error` | Filesystem I/O failure while reading, locking, or inspecting a document. | None |
| `locked` | Another process holds the advisory document lock. | `{ "path": "<path>" }` |
| `stale_content_token` | File bytes changed since the supplied content token; no write occurred. | `{ "expected": "<sha1>", "actual": "<sha1>" }` |
| `stale_head` | Git HEAD changed before `commit`, `fetch/merge`, `push`, `semantic merge`, or `semantic resolution`; no write occurred. | `{ "operation": "<operation>", "expected": "<sha1|null>", "actual": "<sha1|null>" }` |
| `stale_document` | A listed document changed between token check and commit/merge. | `{ "path": "<relative path>", "expected": "<sha1>", "actual": "<sha1>" }` |
| `stale_remote_head` | Fetched remote `main` does not match `expected_theirs` or changed during semantic merge. | `{ "expected": "<sha1>", "actual": "<sha1|null>" }` |
| `dirty_worktree` | Fetch/merge, push, or semantic merge requires a clean worktree. | `{ "entries": ["<path>", ...] }` |
| `semantic_merge_error` | Semantic three-way merge failed or produced invalid bytes, or merge state changed unexpectedly. | None |
| `semantic_resolve_error` | Semantic conflict resolution failed (for example marker association). | None |
| `invalid_conflict_plan` | Missing, extra, duplicate, or incomplete body/discussion conflict choice. | None |
| `unresolved_conflicts` | Git conflicts remain outside the requested documents. | `{ "paths": ["<path>", ...] }` |
| `codec_error` | Format codec error. | None |
| `format_error` | Document format error. | None |
| `domain_refusal` | Core domain refusal, such as corrupt target, ambiguous document, desynchronized target, opposed verdicts, or unsettled policy. | None |
| `history_error` | Review history error. | None |
| `git_error` | System Git invocation failed, path is not a Git repository, HEAD is detached, current branch is not `main`, merge is already in progress, unmerged paths, or invalid staging path (directory, symlink, etc.). | None |
| `serialization_error` | JSON serialization or deserialization failure. | None |
| `atomic_write_error` | Durable atomic replacement failed; original bytes remain. | None |
| `quarantine_overlap` | Edit overlaps a quarantined region. | None |
| `policy_or_recovery` | Operation hits an unsettled policy or recovery requirement. | None |
| `invalid_recovery_request` | Recovery request is incomplete, target is already valid, boundaries are ambiguous, or audit event/association was rejected. | None |
| `recovery_target_not_found` | Recovery mode names a discussion that does not exist. | `{ "discussion_id": "<uuid>" }` |
| `invalid_restore_target` | `restore_from_commit` cannot find the repository/document or the historical document is invalid. | None |
| `malformed_xml_recovery` | Recovery refused malformed XML/metadata. | None |
| `validation_error` | Commit refused because a document is not valid or a post-write validation failed. | None |

## Tools

All 20 tools registered by `TeffMcpServer` are listed below. Tool hints are
the MCP annotations from the server: **RO** = read-only, **D** = destructive,
**OW** = open-world (can interact outside the local process).

| Tool | Required arguments | Optional arguments | Returns | Hints |
|---|---|---|---|---|
| `check` | `paths: string[]` (non-empty) | `strict?: boolean` (default `false`) | `CheckReport` | RO |
| `open` | `path: string` | — | `DocumentView` | RO |
| `reload` | `path: string` | — | `DocumentView` | RO |
| `add_comment` | `path`, `content_token`, `actor`, `start: integer`, `end: integer`, `text: string` | — | `DocumentView` | — |
| `add_suggestion` | `path`, `content_token`, `actor`, `start: integer`, `end: integer`, `replacement: string` | `reason?: string`, `comment?: string` | `DocumentView` | — |
| `reply` | `path`, `content_token`, `actor`, `discussion_id`, `body: string` | — | `DocumentView` | — |
| `suggest_revision` | `path`, `content_token`, `actor`, `discussion_id`, `replacement: string` | `reason?: string` | `DocumentView` | — |
| `reattach` | `path`, `content_token`, `actor`, `discussion_id`, `start: integer`, `end: integer`, `reason: string` | — | `DocumentView` | — |
| `decide` | `path`, `content_token`, `actor`, `discussion_id`, `version_id`, `decision: "accept"\|"reject"\|"withdraw"` | `seen_versions?: string[]` | `DocumentView` | — |
| `resolve` | `path`, `content_token`, `actor`, `discussion_id` | — | `DocumentView` | — |
| `reopen` | `path`, `content_token`, `actor`, `discussion_id`, `body: string` | — | `DocumentView` | — |
| `apply_accepted` | `path`, `content_token`, `discussion_id` | — | `DocumentView` | D |
| `direct_edit` | `path`, `content_token`, `edits: [{start, end, replacement}]` | — | `DocumentView` | D |
| `recover_document` | `path`, `content_token`, `actor`, `reason`, `mode` (tagged enum, no default) | — | `RecoveryView` | D |
| `git_status` | `repo_path` | — | `GitStatusView` | RO |
| `git_commit_signed` | `repo_path`, `message: string`, `documents: [{path, content_token}]` | `expected_head?: string\|null` | `GitCommitView` | — |
| `git_fetch_merge` | `repo_path`, `expected_head`, `remote: string` | — | `GitMergeView` | D, OW |
| `git_push` | `repo_path`, `expected_head`, `remote: string` | — | `GitPushView` | OW |
| `semantic_merge` | `repo_path`, `expected_head`, `remote`, `documents: [{path, content_token}]` | — | `SemanticMergeView` | D, OW |
| `resolve_semantic_conflicts` | `repo_path`, `expected_head`, `expected_theirs`, `remote`, `documents: [{path, content_token}]`, `plans: map<path, ConflictPlan>` | — | `SemanticMergeView` | D, OW |

### Read-only tools

- **`check`** runs the shared checker and never modifies documents. It mirrors
  the CLI checks: `ok` (`0`), `invalid` (`1`), or `unreadable` (`2`). A missing
  or unreadable absolute file is not a tool error; it appears in `files` with
  `readable: false`, `status: "unreadable"`, a `ReadError` diagnostic, and a top
  level `code` of `2`. Empty `paths` or syntactically invalid paths return
  `invalid_input`. `strict: true` turns desynchronized-target warnings into
  `invalid`.
- **`open`** opens an absolute document path through the service and returns
  its `DocumentView`, discussions, conflicts, diagnostics, and current
  `content_token`. It does not write.
- **`reload`** reloads the document from current file bytes, observing external
  edits and returning a fresh `DocumentView` and content token. The server keeps
  no document cache; each call reads current state.
- **`git_status`** is read-only. It inspects Git branch, HEAD commit, detached
  state, cleanliness, upstream, ahead/behind counts, and status entries using
  the system `git` CLI.

The read-only document tools can return `invalid_input`, `io_error`, `locked`,
or service parse errors from the error table; `git_status` returns `git_error`
when `repo_path` is not inside a Git worktree.

### Review mutation tools

All return the updated `DocumentView` after an atomic write, validation, and
reparse. They refuse stale content tokens with `stale_content_token` and do not
write when refused.

- **`add_comment`** adds a comment discussion anchored to the body byte range
  `[start, end)`. `text` is the comment. The body text is preserved; a marker
  and footnote metadata are added.
- **`add_suggestion`** creates a new discussion containing a pending proposal
  that replaces body bytes `[start, end)` with `replacement`. Optional `reason`
  and `comment` are stored as rationale/opening comment. The proposal is pending
  and is not applied to the body by this call.
- **`reply`** appends a reply with `body` to discussion `discussion_id`.
- **`suggest_revision`** adds a new proposal version to an existing discussion
  without applying it. Optional `reason` is recorded.
- **`reattach`** reattaches a discussion to a new body byte range
  `[start, end)` with a required non-empty `reason`; it is used for
  desynchronized discussions and records a reattach event.
- **`decide`** records `accept`, `reject`, or `withdraw` on the exact version
  `version_id` in discussion `discussion_id`. `seen_versions` lists versions
  already seen by the decider. Accepting does not change body bytes; use
  `apply_accepted` for that.
- **`resolve`** marks discussion `discussion_id` resolved, keeping its marker
  and history.
- **`reopen`** reopens a resolved discussion with follow-up text `body`.
- **`apply_accepted`** applies the sole accepted suggestion effect of
  `discussion_id` to the Markdown body. It is refused when acceptance is
  conflicting, stale, desynchronized, corrupt, or not applicable. It does not
  take an `actor`.
- **`direct_edit`** replaces body byte ranges with UTF-8 Markdown. Supply at
  least one edit. Ranges must not overlap each other or quarantined bytes.
  Each range must use UTF-8 boundaries and satisfy `start <= end`.
  If a range crosses a discussion marker, Teff keeps the marker at the end of
  the replacement. If the selected text no longer matches its digest, the
  discussion reports `health: "desync"`. Use `reattach` to select the new
  text. `direct_edit` does not take an `actor`.

### Explicit recovery

**`recover_document`** is the only tool that can repair or remove damaged Teff
state. It requires `path`, the current `content_token`, non-empty `actor`,
non-empty `reason`, and an explicit `mode` object. Omitting `mode` is invalid;
there is no default. The tagged modes are:

```json
{ "mode": "restore_from_commit", "commit": "<40 lowercase hex SHA>" }
```

Reads the document at the full commit SHA from the Git repository containing
the file, verifies the historical document is valid, and overwrites the file.

```json
{ "mode": "remove_discussion", "discussion_id": "<canonical UUIDv7>" }
```

Teff removes the damaged discussion, its marker and any separator unique to
its definition. The Markdown body stays unchanged. If the boundaries are
ambiguous or the result is not clean, Teff refuses removal.

```json
{ "mode": "accept_current_bytes", "discussion_id": "<canonical UUIDv7>" }
```

Accepts the current bytes of the damaged discussion, appends a `recover` event
with the actor, reason, and UTC timestamp, and recomputes the root.

On success it returns `RecoveryView`: the recovered `document` and a structured
`receipt` containing the mode, target, actor, reason, and remaining quarantine.
Recovery errors include `invalid_input`, `invalid_recovery_request`,
`recovery_target_not_found` (with `discussion_id` details),
`invalid_restore_target`, `malformed_xml_recovery`, and `stale_content_token`.
Recovery does not commit the result.

### Git tools

Git tools invoke the system `git` command with fixed arguments (never a shell)
and keep Teff writes on `main`. Signature policy, credentials, and hooks remain
external Git configuration. `git_commit_signed` creates a signed commit
(`git commit -S`).

- **`git_status`** takes `repo_path` (absolute path anywhere inside the work
  tree) and returns `GitStatusView`.
- **`git_commit_signed`** stages the listed repository-relative `documents` and
  creates a signed commit on `main`. `expected_head` must equal current HEAD, or
  be omitted/`null` for an unborn branch. Each document's `content_token` must
  match current bytes, and every listed document must be valid (`validation_error`
  otherwise). It refuses non-`main`/detached HEAD, HEAD races (`stale_head`
  with `operation: "commit"`), stale documents (`stale_document`), existing
  merge state, and unmerged paths (`git_error`). Returns `GitCommitView`.
- **`git_fetch_merge`** requires `main`, current worktree clean, and
  `expected_head` equal to HEAD. It fetches `main` from `remote` and merges it,
  returning `GitMergeView` with outcome `up_to_date`, `fast_forward`, `merged`,
  or `conflicts`. Conflicts are reported with paths and stages and are not
  resolved automatically. Dirty worktree yields `dirty_worktree`; changed HEAD
  yields `stale_head` with `operation: "fetch/merge"`.
- **`git_push`** requires `main`, `expected_head` equal to HEAD, and no
  in-progress merge/conflicts. It pushes `main` to `remote` and returns
  `GitPushView`. Changed HEAD yields `stale_head` with `operation: "push"`.
- **`semantic_merge`** requires `main`, a clean worktree, `expected_head` equal
  to HEAD, and a non-empty, duplicate-free list of `documents` with current
  content tokens. It fetches `main` from `remote` and semantically three-way
  merges each listed document. If any document reports conflicts, it returns
  `SemanticMergeView` with `status: "conflicts"`, `conflict_report`, and
  `merge_commit: null`; it leaves HEAD, the worktree, and MERGE_HEAD untouched.
  If the remote commit descends from local `HEAD`, Teff advances `main` to
  that commit and returns `fast_forward`. No new commit is necessary.
  If local `HEAD` already contains the remote commit, Teff returns `up_to_date`.
  A clean merge of divergent histories returns `clean` and a signed merge commit.
  Errors include `stale_head` (`operation: "semantic merge"`),
  `stale_remote_head`, `dirty_worktree`, `stale_document`,
  `semantic_merge_error`, `unresolved_conflicts`, and `invalid_input`.
- **`resolve_semantic_conflicts`** resolves every reported semantic conflict
  and completes the merge atomically. Like `semantic_merge`, it requires
  `main`, a clean worktree, and `expected_head` equal to HEAD. It takes the same
  `documents`, plus `expected_theirs` (the `theirs` commit from the conflict
  report) and a `plans` map keyed by repository-relative path. Every listed
  document needs an entry and no extra paths are allowed. Each plan has:
  - `body`: array of `{ "index": <zero-based hunk index>, "choice": "base"|"ours"|"theirs"|"delete" }` for every reported body conflict hunk, and
  - `discussions`: array of `{ "discussion_id": "<UUIDv7>", "choice": "base"|"ours"|"theirs"|"delete" }` for every reported discussion conflict.

  Missing, extra, or duplicate choices return `invalid_conflict_plan`. The tool
  re-fetches the remote, verifies the fetched commit equals `expected_theirs`
  (`stale_remote_head` otherwise), applies all plans, validates the merged
  documents, and completes the merge. Any failure aborts an in-progress merge
  and leaves the repository unchanged. On success it returns a
  `SemanticMergeView` with the merge commit and `status: "clean"`.

## Return models

Fields below are the JSON shapes produced from `teff_service::types`. Optional
fields are `null` when absent unless marked otherwise.

### `CheckReport` and `FileCheckView`

- `CheckReport`: `strict: boolean`, `status: "ok" | "invalid" | "unreadable"`,
  `code: 0 | 1 | 2`, `files: FileCheckView[]`.
- `FileCheckView`: `path: string`, `readable: boolean`,
  `status: "ok" | "invalid" | "unreadable"`, `code: 0 | 1 | 2`,
  `content_token: string | null`, `valid: boolean`, `has_stale: boolean`,
  `diagnostics: DiagnosticView[]`, `discussions: DiscussionSummaryView[]`.
- `DiagnosticView`: `kind: string`, `severity: "error" | "warning"`,
  `span: { start: number, end: number } | null`, `discussion_id: string | null`,
  `message: string`.
- `DiscussionSummaryView`: `id`, `occurrence`, `health: "clean" | "desync" |
  "bad"`, `synced: boolean`, `root_valid: boolean`, `thread_status: "open" |
  "resolved" | "reopened"`, `unresolved: boolean`.

### `DocumentView`

`DocumentView` is returned by `open`, `reload`, all review mutation tools, and
inside `RecoveryView.document`.

- Top level: `path: string`, `content_token: string`, `revision: number`,
  `raw_bytes: number`, `body: string`, `public_markdown: string`, `valid: boolean`,
  `has_stale: boolean`, `ambiguous: boolean`, `structure_ok: boolean`,
  `outcome: "clean" | "desynchronized" | "invalid"`, `quarantine: QuarantineView`,
  `diagnostics: DiagnosticView[]`, `discussions: DiscussionView[]`,
  `conflicts: ConflictView[]`.
- `QuarantineView`: `affected_discussions: string[]`, `commit_blocked: boolean`,
  `ordinary_writes_disabled: boolean`, `preserved_raw_document: boolean`,
  `spans: [{ span: { start, end }, kind: string }]`.
- `DiscussionView`: `id: string`, `occurrence: string`, `summary: string`,
  `anchor: AnchorView`, `actual_sha1: string | null`, `synced: boolean`,
  `health: "clean" | "desync" | "bad"`, `root: string | null`,
  `computed_root: string | null`, `marker_span: SpanView | null`,
  `definition_span: SpanView | null`, `unresolved: boolean`,
  `thread_status: "open" | "resolved" | "reopened"`, `events: EventView[]`,
  `proposals: ProposalView[]`, `conflict: ConflictView | null`,
  `opaque_quarantined: boolean`.
- `AnchorView`: `marker_endpoint: number`, `byte_length: number`,
  `expected_sha1: string`.
- `EventView`: `id`, `kind`, `actor: string | null`, `text: string | null`,
  `reason: string | null`, `version: ProposalVersionView | null`,
  `decision: string | null`, `seen_replies: string[]`,
  `seen_versions: string[]`, `attributes: [{ name, value }]`.
- `ProposalVersionView`: `id`, `thread`, `revision: number`, `occurrence`,
  `anchor: AnchorView`, `effect: string`.
- `ProposalView`: `version: ProposalVersionView`, `verdict: string`,
  `superseded: boolean`, `rejected: boolean`, `accept_contributors: string[]`.
- `ConflictView`: `occurrence: string`, `effects: [{ effect: string,
  contributors: string[] }]`.

### `RecoveryView`

`RecoveryView`: `document: DocumentView`, `receipt: RecoveryReceipt`.
`RecoveryReceipt`: `mode` (the same tagged object passed in), `target: string`
(commit SHA for restore, discussion id otherwise), `actor: string`,
`reason: string`, `remaining_quarantine: QuarantineView`.

### Git views

- `GitStatusView`: `on_main: boolean`, `branch: string | null`,
  `commit: string | null`, `detached: boolean`, `clean: boolean`,
  `upstream: string | null`, `ahead: number | null`, `behind: number | null`,
  `entries: [{ path, original_path: string | null, kind: "ordinary" |
  "rename_or_copy" | "unmerged" | "untracked" | "ignored", index_status:
  string | null, worktree_status: string | null }]`.
- `GitCommitView`: `commit: string`, `branch: string`, `staged_paths: string[]`,
  `message: string`.
- `GitMergeView`: `outcome: "up_to_date" | "fast_forward" | "merged" |
  "conflicts"`, `commit: string | null`, `previous: string | null`,
  `target: string | null`, `conflicts: [{ path: string, stages: string[] }]`
  where each stage string has the form `stage:mode:object`.
- `GitPushView`: `remote: string`, `refspec: string`,
  `status: "new_branch" | "fast_forward" | "up_to_date"`, `summary: string`.

### `SemanticMergeView`

`SemanticMergeView`: `status: string` (`clean`, `up_to_date`, `fast_forward`,
or `conflicts`), `ours: string`, `base: string`, `theirs: string`,
`merge_commit: string | null`, `parents: string[]`,
`documents: SemanticDocumentMergeView[]`,
`conflict_report: SemanticConflictReportView | null`.

- `SemanticDocumentMergeView`: `path: string`, `status: "clean" | "conflicts"`,
  `merged: number[] | null` (merged document bytes when clean),
  `conflict_report: DocumentConflictReportView | null`.
- `SemanticConflictReportView`: `documents: DocumentConflictReportView[]`.
- `DocumentConflictReportView`: `path: string`, `body: [{ base: string,
  ours: string, theirs: string }]`, `definitions: [{ discussion_id: string,
  kind: DiscussionConflictKindView }]`.
- `DiscussionConflictKindView` is tagged by `kind`:
  - `anchor_occurrence`: `base`, `ours`, `theirs` (each
    `{ occurrence, byte_length, expected_sha1 }` or `null` for `base`);
  - `summary`: `base: string | null`, `ours: string`, `theirs: string`;
  - `event_id_collision`: `event_id`, `ours: [{ name, value }]`,
    `theirs: [{ name, value }]`;
  - `event_id_across_discussions`: `event_id`, `first_discussion`,
    `second_discussion`;
  - `delete_vs_modify`;
  - `cleanup_vs_reply`;
  - `marker_association`: `message: string`.

## Safety boundary

- **Process isolation and network.** The MCP server is a stdio-only local
  process with no authentication layer, listening socket, or remote endpoint.
  The four Git remote tools are annotated `open_world_hint = true` because they
  shell out to the system `git` command, which can contact the configured
  `remote` for fetch/push; all document and status tools are
  `open_world_hint = false`. The process runs with the invoking user's filesystem
  and Git permissions and inherits system Git configuration, credentials, hooks,
  and signing setup.
- **No authenticated identity.** `actor` is an attribution label supplied by the
  caller and stored in events and recovery receipts. It is not an authenticated
  user or agent identity. The server requires no separate agent identity or
  human approval step. Signatures are Git commits signed externally; Teff embeds
  no signatures, and a valid Git signature binds a snapshot, not individual
  review actions.
- **Optimistic concurrency.** Every document mutation requires the current
  `content_token` (SHA-1 of exact raw bytes). The service acquires an advisory
  exclusive lock keyed by canonical document path (lock files live in the OS
  temporary directory, so atomic replacement does not invalidate the lock),
  re-reads bytes under the lock, verifies the token, validates the result, and
  performs an atomic durable replacement. A stale token or lock contention
  returns an error and leaves bytes unchanged.
- **Quarantine and ordinary writes.** Corrupt discussions are preserved as
  quarantined bytes. Ordinary edits that would touch corrupt or quarantined
  state are refused; edits that leave corrupt bytes intact and target unrelated
  clean state may proceed. Ambiguous marker/footnote boundaries are read-only:
  writes are refused and checks fail in both strict and default modes. A document
  with quarantined corruption blocks commits (`validation_error` on
  `git_commit_signed`).
- **Explicit recovery only.** `recover_document` has no default mode. It always
  requires the current content token, non-empty actor and reason, and one
  explicit mode. It refuses malformed XML, missing targets, invalid historical
  documents, already-valid targets, and ambiguous boundaries. `restore_from_commit`
  only accepts a valid historical document from the containing Git repository.
  `accept_current_bytes` records an audit event. Recovery changes bytes but
  never commits.
- **Git write guards.** Commit, fetch/merge, push, and semantic merge refuse a
  non-`main` branch or detached HEAD. Commit, fetch/merge, push, semantic merge,
  and semantic resolution require the expected HEAD commit. Fetch/merge,
  semantic merge, and semantic resolution require a clean worktree. Commit,
  semantic merge, and semantic resolution verify document content tokens.
  Commits validate that every listed document is valid and stage only validated
  repository-relative regular files. Semantic conflict resolution requires
  complete path-keyed plans and leaves the repository unchanged (aborting an
  in-progress merge) on failure. The adapter never resolves raw Git conflicts
  or rewrites history on its own.
- **Path containment.** Document paths are syntactically validated before the
  service: absolute normalized paths without traversal for file tools, and
  normalized repository-relative paths without traversal for Git document and
  plan keys. The system Git adapter additionally rejects directory,
  symlink, and non-regular staging targets.
- **Integrity limits.** SHA-1 is used for fragment digests and Merkle roots by
  approved decision; it is not collision-resistant against a determined
  attacker, and discussion roots are unkeyed and can be recomputed by any
  writer. A current-file check cannot prove that nobody deleted a complete
  marker-footnote pair; use trusted Git history for that check.
