# Troubleshooting

## Where Teff reports problems

- **Desktop UI notices** show `<code>: <message>` for service errors. A rejected
  editor save shows `Edit rejected [<code>]: <message>` and restores the last
  confirmed body. The **Review** panel lists document diagnostics as
  `<severity>: <Kind> - <message> (<raw span>) [discussion <id>]` and shows
  quarantine details and acceptance conflicts. The **Git** panel shows
  `code: message` for repository and merge errors.
- **MCP tools** return an error envelope in structured content:
  `{ "error": { "code": "...", "message": "...", "details": ... } }`. Details are
  included for stale tokens/HEADs/documents, dirty worktrees, unresolved
  conflicts, locked documents, and missing recovery targets. Adapter validation
  failures use code `invalid_input`.
- **CLI** writes per-file reports to standard output and exits `0`, `1`, or `2`.
  Invalid invocation and report-write failures go to standard error. See
  [CI checks section](#ci-check-problems) below.

## Error codes and remedies

| Code | Typical cause | What to do |
|---|---|---|
| `invalid_input` | Bad path, malformed token/SHA/UUID, empty actor/reason, empty or duplicate documents, invalid bounds, non-UTF-8 boundary, out-of-range body edit, or MCP parameter validation failure | Check the message and [input validation rules](#mcp-input-validation). Use absolute normalized document paths and normalized repository-relative paths for Git operations. |
| `stale_content_token` | The file changed since the view that supplied the content token; another writer or external edit occurred | Reload the document (`Reload` in the UI, `reload` in MCP) and retry with the new token. The rejected write changed nothing. |
| `locked` | Another Teff operation holds the advisory document lock for that canonical path | Wait for the other open session/operation to finish. Locks are advisory files in the OS temporary directory; they do not block ordinary non-Teff tools, so an external editor can still change the bytes and cause a stale token. |
| `stale_head` | Git `HEAD` is not the expected commit, or a branch operation raced with another commit | Refresh Git status and retry with the current `expected_head`. No write occurred. |
| `stale_document` | A document's bytes no longer match the token supplied in a commit, semantic merge, or resolution request | Reload/open the document and retry with the fresh token. |
| `stale_remote_head` | Remote `main` moved after the conflict report was produced | Re-run the semantic merge, choose resolution plans for the new conflict report, and retry with the new `expected_theirs`. No merge commit was completed. |
| `dirty_worktree` | Fetch/merge, semantic merge, or conflict resolution requires a clean worktree; uncommitted, staged, or untracked entries exist | Commit, stash, or clean the listed entries using ordinary Git, then retry. Teff does not stash automatically. |
| `validation_error` | Document is invalid/ambiguous/corrupt for a commit, or a mutation would introduce invalid metadata or alter quarantined bytes | Recovery may be required; run `teff check` to see diagnostics. Commit only valid documents (desync is valid). |
| `domain_refusal` | Domain refusal or unsettled policy: ambiguous document, corrupt target, desynchronized target, acceptance conflict, opposed verdicts, partial/nested overlap, cleanup versus reply, missing common-base provenance, or applying without a sole accepted effect | Read the message. For desync, reattach. For corrupt metadata, use explicit recovery. For conflicts or opposed verdicts, no automatic winner exists; resolve content outside the automatic path. |
| `quarantine_overlap` | A body edit or marker/definition mutation overlaps a quarantined region | Edit only bytes outside the preserved quarantine, or recover the document first. |
| `policy_or_recovery` | Service-level refusal for an unsettled policy or recovery-required state | Check whether the operation is supported; use explicit recovery for damaged metadata. |
| `invalid_recovery_request` | Missing/empty actor or reason, missing/unknown recovery mode, ambiguous boundaries, intact root for accept, or unavailable recovery target/association | Fill all recovery fields explicitly; use the correct mode and target. See [Recovery](recovery.md). |
| `malformed_xml_recovery` | Remove/accept recovery targeted malformed XML or metadata | Neither remove nor accept repairs malformed XML. Restore from a valid commit or repair outside Teff. |
| `recovery_target_not_found` | Recovery discussion ID does not exist | Reload and select an existing discussion ID. |
| `invalid_restore_target` | Empty/missing commit, document outside a Git worktree, historical path absent or non-regular, or historical document fails validation | Choose a commit that contains a valid regular file at the same repository-relative path. |
| `semantic_merge_error` | Input document invalid, merge base problem, codec or merge failure, or stale merge coordinates | Verify both sides are valid Teff documents and retry; inspect diagnostics. |
| `semantic_resolve_error` | Resolution failed during marker association or merge reconstruction | Recheck the conflict report and choices; rerun the merge. |
| `invalid_conflict_plan` | Missing/extra document plan, missing/duplicate/extra body or discussion choice, or unavailable `base` choice | Supply one plan per listed document and exactly one valid choice per reported body hunk and discussion conflict. |
| `unresolved_conflicts` | Git conflict entries remain outside the requested documents after staging a resolution | Resolve or clear the unrelated Git conflicts before retrying. |
| `git_error` | Not a Git repository, non-main/detached HEAD, signing failure, remote/auth failure, rejected push, merge already in progress, unmerged paths, invalid path/remote/message, or Git command failure | Check the Git message; see [Git problems](#git-and-signing-problems). |
| `io_error` | File read/write, lock file, or directory access failed | Check path existence and permissions. Missing recovery restore paths report `invalid_restore_target` instead. |
| `atomic_write_error` | Atomic replacement or directory sync failed; original file preserved | Check directory permissions and disk state, then retry. |
| `codec_error`, `format_error`, `history_error`, `serialization_error` | Internal parsing/encoding/history/serialization refusal | Usually follows an invalid document or malformed request; inspect the message and diagnostics. Report a bug if it occurs on a document `teff check` deems valid. |

## Stale token and stale selection

`stale_content_token` means the raw file bytes changed under an operation (for
example an external editor saved the file). Reload and reapply.

Separate from that, a discussion can be **desynchronized**: metadata is intact,
but the bytes selected by its anchor no longer match the stored fragment SHA-1.
This typically happens after an external edit inside the selected fragment.

Symptoms and behavior:

- header `desync` badge, document health `desynchronized`, discussion
  `health: desync`, `synced: false`, and **Target desynchronized** warning;
- `teff check` prints `warning [DesynchronizedTarget]` and exits 0 by default;
  `--strict` reports `invalid` and exits 1;
- reading, replies, and resolving remain allowed; applying is refused;
- the stored expectation is not rewritten.

To repair, select the new body range and use **Reattach to selection** with a
reason. Reattachment creates a new occurrence/anchor and preserves prior
proposal versions; propose and decide a new version for the new target. If you
only edited Markdown outside every selected fragment, discussions stay
synchronized and metadata is unchanged.

## Invalid Teff metadata diagnostics

Diagnostics appear in the UI document health list and in CLI/MCP check reports.
Kinds visible in this tree include:

| Group | Diagnostic kinds | Typical response |
|---|---|---|
| Teff syntax and association | `InvalidMarker`, `InvalidId`, `InvalidSummary`, `MalformedDefinition`, `OrphanMarker`, `OrphanDefinition`, `DuplicateMarker`, `DuplicateDefinition`, `UnsortedDefinitions`, `DefinitionsNotAtEnd`, `UnexpectedTeffSyntax`, `InvalidUtf8`, `AmbiguousBoundary` | Usually a hand edit broke Teff marker/footnote syntax or association. `teff check` fails with exit 1. Ambiguous boundaries make the document read-only; malformed/ambiguous cases cannot be fixed by accept/remove recovery, so restore a valid commit or repair carefully. |
| Metadata XML | `MalformedXml`, `InvalidXmlStructure`, `XmlTextNotAllowed`, `ImplicitClosingTag`, `InvalidAnchor`, `UnsortedEvents`, `DuplicateEvent`, `NonCanonicalXml` | Metadata XML is malformed or non-canonical. `accept_current_bytes` refuses malformed metadata; restore from a valid commit unless the file can be repaired safely outside Teff. |
| Merkle integrity | `RootMismatch` | Stored per-discussion root does not match computed root. If structure is otherwise parseable, explicit `accept_current_bytes` can append a `recover` event and recompute the root; `remove_discussion` can remove that record if the rest becomes clean; or restore from a commit. |
| Selection warning | `DesynchronizedTarget` (severity `warning`) | External edit inside the selected fragment; metadata is intact. Reattach, or accept the default-only CI warning. |
| Read failure | `ReadError` (severity `error`) | CLI could not read the input; exit code 2. Check the path and permissions. |

`teff check` prints diagnostics with the file path, byte span when known,
severity, kind, message, and affected discussion ID when identifiable. Every
input is checked; the exit code is the maximum severity across inputs.

## CI check problems

- **Exit 1 on `--strict` with only a desync warning**: expected. Detection of a
  desynchronized selection is a warning by default (exit 0) and fails under
  `--strict` (exit 1). Open threads, pending suggestions, and plain Markdown
  still pass both modes.
- **Exit 1 on a file with bad metadata**: inspect the `error [<Kind>]:` lines.
  `teff check` never repairs files; use the desktop/MCP recovery workflow or fix
  the source.
- **Exit 2 with no report for some files**: invalid invocation (for example no
  `PATH` argument) or a read error. One unreadable input makes the overall exit
  2 even if other files are invalid; readable files are still checked and
  reported. A missing path appears as `<path>: unreadable` plus
  `error [ReadError]`.
- **File order differences**: per-file statuses and overall exit code do not
  depend on input order. Report file order follows the supplied paths;
  diagnostics are sorted within a file. Do not parse exact diagnostic ordering
  or alias spelling as a stable API.
- **Plain Markdown or no Teff data**: passes in both modes. `teff check` never
  writes, repairs, signs, or commits.

## Git and signing problems

- **"current branch is X; Teff writes require main" / "HEAD is detached"**:
  switch to `main` with ordinary Git (`git switch main`). Teff commit, plain
  fetch/merge, semantic merge, and push all require `main`. Detached HEAD is
  refused even if it points at a commit.
- **Signing failure (`git_error`)**: confirm Git can sign on its own, for example
  `git config user.name`, `user.email`, `gpg.format`, `user.signingkey`, and
  `gpg.ssh.allowedSignersFile` for SSH signing. Teff runs `git commit -S` (and
  signed merge completion); it does not configure keys. A failed signing during
  semantic conflict resolution aborts the merge and restores the working tree
  and HEAD.
- **Push rejected (`git_error`)**: remote policy, authentication, non-fast-forward
  remote changes, or branch protection refused the update. Teff never forces.
  Fetch and semantically merge main, resolve any conflicts, then push.
- **Dirty worktree refusal**: commit, stash, or remove listed changes. Untracked
  files also make the worktree dirty for merge operations. Teff does not
  autostash. Push requires no merge in progress and no unmerged paths, but does
  not require an otherwise clean worktree.
- **"a merge is already in progress" / "unmerged paths remain"**: finish or
  abort the existing Git merge, or resolve unmerged index entries, before using
  Teff Git operations. The plain `git_fetch_merge` path can leave ordinary merge
  conflicts for manual resolution; the desktop UI uses semantic merge, which
  reports conflicts without starting a merge.
- **Document path rejected**: paths for commit/document tokens must be
  repository-relative normalized paths naming a regular file. Absolute paths,
  `.`/`..` components, `.git` components, directories, symlinks, and paths
  traversing symlinks are refused. Use exact file paths, one per line in the UI.
- **Nothing staged or wrong commit contents**: Teff stages the listed documents
  before committing. Git commits the whole current index, so unrelated staged
  changes would also be included; unstage unrelated changes first.
- **Remote `main` moved during resolution**: `stale_remote_head`. Re-run
  `semantic_merge`, inspect the new conflict report, and submit fresh plans.
- **Conflicts appear after semantic merge**: use **Semantic conflicts** choices
  (one for every body hunk and every conflicting discussion across all documents)
  then **Resolve all conflicts and complete merge**, or discard choices with
  **Clear conflict choices**. Incomplete plans fail with
  `invalid_conflict_plan` and leave the repository unchanged.

## Desktop editor and UI issues

- **Actor required**: enter a non-empty actor in the header. The actor is an
  attribution label stored in local storage, not authentication. Empty or
  whitespace-only actor fails review actions and recovery.
- **Rendered edit refuses to map**: Teff could not convert the rendered edit to a
  safe source-preserving Markdown edit. Switch to **Source** mode for byte-exact
  editing. The refused transaction is not saved.
- **Discussion or suggestion "unresolved in rendered view"**: anchor text is
  repeated, spans incompatible rendered blocks, or has no rendered text. Use
  **Source** mode to select it, or reattach the discussion to an unambiguous
  range.
- **Select range does nothing / anchor unavailable**: the stored anchor range is
  outside the current body or not on UTF-8 boundaries. Inspect the warning and
  reattach the discussion to a valid selection after reloading.
- **Apply accepted effect disabled**: check whether the target is desynchronized,
  the discussion is corrupt (`health: bad`), there is an acceptance conflict, or
  the document is ambiguous. Fix that condition first (reattach, recovery, or
  content conflict resolution).
- **Document read-only**: ambiguous Teff boundaries or invalid UTF-8 make writes
  impossible by design. Recovery restore from a valid commit is the usual path;
  remove/accept require unambiguous metadata structure.
- **Open/Reload failed**: check the document path exists and is readable. The UI
  displays the backend code and message in the notice area.
- **Git panel shows repository error**: enter a path inside an existing Git work
  tree as repository root or a path `git rev-parse --show-toplevel` can resolve;
  confirm remote name (default `origin`) exists. The Tauri `git_repo_root`
  command is used to suggest the root and relative commit path.

## Recovery problems

- **"Choose an explicit recovery mode"**: recovery has no default. Select one of
  **Restore document from Git commit**, **Remove corrupt discussion (preserve
  unrelated bytes)**, or **Accept current bytes for discussion (audit event)**.
- **"document recovery requires non-empty actor and reason"**: fill both fields
  with non-whitespace text.
- **Accepts refused on malformed XML**: accept-current-bytes only fixes a root
  mismatch with parseable canonical fields. Use restore from commit or repair
  outside Teff. Remove-discussion also refuses malformed metadata and ambiguous
  associations.
- **Remove refuses because the result is not clean**: another corrupt discussion
  or invalid byte region remains. Fix other records with accept-current-bytes
  one at a time, or restore the whole document from a valid commit.
- **Accept refuses "root is already valid"**: no recovery is needed for that
  discussion; it is not corrupt. Use reattach for desync.
- **Restore refuses target**: the commit must exist, contain a regular file at
  the same relative path, and those bytes must pass Teff validation. An
  uncommitted-invalid historical file is rejected, not written.
- **Stale token in recovery**: reload the document and submit the new content
  token; recovery never overwrites a file that changed since the view was read.
- **Write failed with `atomic_write_error`**: check directory permissions and
  disk space; original bytes were preserved.

## MCP input validation

MCP tools validate inputs strictly before calling the service:

- Document/scalar paths must be absolute, non-empty, contain no NUL, and have no
  `.` or `..` components.
- Repository-relative paths must be non-empty, relative, end without `/`, and
  contain only normal components.
- `content_token` must be exactly 40 lowercase hexadecimal characters (SHA-1 of
  raw file bytes).
- Commit SHAs (`expected_head`, `expected_theirs`, recovery restore commit) must
  be exactly 40 lowercase hexadecimal characters. `expected_head` may be omitted
  or `null` for an unborn branch on `git_commit_signed`.
- Discussion, occurrence, event, and proposal version IDs must be canonical
  lowercase hyphenated UUIDv7 with the RFC 4122 variant.
- `actor` must be non-empty after trimming; recovery `reason` must be non-empty.
- `check.paths` must contain at least one path.
- `strict` on `check` defaults to `false`.
- `recover_document.mode` has no default and must be one of the three explicit
  tagged modes.

Failures are returned as `invalid_input` with a message naming the field.

## Build and tooling problems

- **Missing Tauri/GTK/WebKit pkg-config dependencies on Linux**: enter the Nix
  devshell (`nix develop`); `flake-file.nix` adds `dbus`, `gtk3`,
  `webkitgtk_4_1`, `libsoup_3`, `librsvg`, and `xz` on Linux. Do not hand-edit
  `flake.nix`; regenerate it with `nix run .#write-flake`.
- **Frontend dependency or build failure**: run `pnpm install
  --frozen-lockfile` in `crates/teff-desktop/ui`, then run Tauri from
  `crates/teff-desktop` using `ui/node_modules/.bin/tauri dev` or `tauri build`.
  Frontend scripts are `pnpm typecheck` (`tsc --noEmit`), `pnpm test`
  (`vitest run`), and `pnpm build` (`tsc --noEmit && vite build`).
- **Rust version**: workspace MSRV is Rust 1.92 (edition 2024), set by `tauri`
  2.13.1; the locked devshell provides a satisfying toolchain.
- **Fuzz smoke runs on Nix**: Nix Rust does not provide AddressSanitizer support;
  `DEPENDENCIES.md` records that smoke runs used `cargo-fuzz --sanitizer none`
  with `RUSTC_BOOTSTRAP=1`, while deterministic cargo-fuzz regression tests are
  the checked proof. The `fuzz/` directory is a separate workspace.
- **Command-line binary name**: the CLI crate is `teff-cli` and its binary is
  `teff`; the MCP binary is `teff-mcp`. Use `cargo run -p teff-cli -- check ...`
  or `target/debug/teff check ...` if `teff` is not on your `PATH`.

## Known limits that are not bugs

- Cleanup of resolved discussions for publication is not implemented; cleanup
  versus a concurrent reply is an unsettled policy refusal.
- Opposed verdicts on one exact proposal version have no automatic winner.
- Partial/nested overlap application is refused; the overlap policy is
  unsettled.
- A current-file check cannot detect deletion of a complete marker-footnote
  pair; compare against a trusted Git snapshot.
- SHA-1 unkeyed roots and caller-supplied actor labels do not authenticate
  authorship; Git commit signatures bind snapshots only and are external.
- Rendered editing intentionally refuses unmapable edits; Source mode is the
  exact fallback.
- `teff check` reports diagnostic presentation may vary in path aliasing and
  ordering; exit status and per-file status are the stable contract.
