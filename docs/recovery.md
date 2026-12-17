# Recovery

Recovery is an explicit, actor-attributed operation for a document whose Teff
metadata is damaged. Teff never runs recovery automatically, never guesses a
marker or footnote association, and never silently repairs or rehashes a
discussion. Ordinary edits cannot repair a corrupt record for you.

## When recovery is offered

A document normally has three distinct states:

- **Desynchronized target** (`health: desync`): metadata and Merkle root are
  intact, but the selected body bytes no longer match the stored fragment
  digest. The document is still valid. Reading, replies, and resolve work;
  applying suggestions is refused; commits and default checks are allowed. This
  is fixed with **Reattach to selection** or a fresh proposal, not with
  document recovery.
- **Corrupt/quarantined record** (`health: bad`, invalid Merkle root, malformed
  XML, bad association, or other validation errors): Teff preserves the raw
  bytes of the affected region, refuses writes that touch it or its record,
  blocks commits of the document, and reports quarantine. Explicit recovery is
  required before the document is valid and committable again.
- **Ambiguous boundaries or invalid UTF-8** (`ambiguous`, read-only): Teff
  cannot isolate Teff regions safely. All ordinary writes and commits are
  refused while inspection and explicit recovery that does not require an
  unambiguous span (such as restoring from a commit) remain available.

In the desktop **Review** panel, the document health section shows `invalid` or
`quarantine` details: `commit blocked`, `ordinary writes disabled`, `raw bytes
preserved`, affected discussion IDs, and raw byte spans with their diagnostic
kind. The **Document recovery** controls appear when the document is invalid,
has a blocked commit, has ordinary writes disabled, or has quarantine spans.
After a successful recovery, a **Recovery receipt** is shown above the
discussion list until another document is opened or reloaded.

## Request contract

Every recovery request has four required inputs:

- `content_token`: the current content token (lowercase SHA-1 of the exact raw
  file bytes) from the latest opened or mutated document view. The MCP tool
  requires exactly 40 lowercase hexadecimal characters.
- `actor`: non-empty attribution label for the recovery. This is a
  caller-supplied label, not an authenticated identity.
- `reason`: non-empty explanation recorded in the receipt and, for
  `accept_current_bytes`, in an audit event.
- `mode`: one explicit recovery mode. There is no default mode; omitting
  `mode`, using an unknown mode, or leaving the UI selector on its placeholder
  is rejected.

The desktop controls are:

- **Recovery mode** selector with the three labels below;
- **Target commit** for restore, or **Target discussion** for remove/accept;
- **Recovery actor** and **Recovery reason**;
- **Recover document** button.

The shared service operation is `TeffService::recover_document`. The MCP tool
is `recover_document`; the Tauri command is `recover_document`. The CLI
`teff check` command has no recovery option and never modifies files.

JSON mode shapes, as accepted by the MCP tool:

```json
{ "mode": "restore_from_commit", "commit": "<40-char lowercase SHA>" }
{ "mode": "remove_discussion", "discussion_id": "<canonical lowercase UUIDv7>" }
{ "mode": "accept_current_bytes", "discussion_id": "<canonical lowercase UUIDv7>" }
```

## Mode 1: restore from commit

UI label: **Restore document from Git commit** (`restore_from_commit`).

```json
{ "mode": "restore_from_commit", "commit": "<commit>" }
```

Teff reads the document bytes at the repository-relative document path from the
given Git commit, validates them with the same Teff parser and root checks as a
normal check, and overwrites the current document with those exact bytes.

Preconditions and behavior:

- The document must be inside a Git work tree. Its path must exist at the given
  commit as a regular file (not a directory, symlink, or gitlink).
- The historical bytes must be valid: structure intact, no quarantine, and all
  Teff discussion roots correct. Desynchronized-but-intact historical bytes are
  valid because desync is not corruption.
- The commit must resolve to a commit object; an empty, missing, or unresolvable
  commit fails with `invalid_restore_target`.
- The entire current document is replaced. Uncommitted current content,
  including valid discussions outside the corruption, is discarded. This is
  intentional and explicit; choose a commit that contains the content you want.
- The receipt `target` is the commit value from the request.
- Restore overwrites the working file only. It does not stage, sign, or create a
  Git commit.

Use this mode when you need a known-good version and prefer to discard the
damaged file's bytes. Use `remove_discussion` or `accept_current_bytes` when you
must keep the rest of the current document.

## Mode 2: remove discussion

UI label: **Remove corrupt discussion (preserve unrelated bytes)**
(`remove_discussion`).

```json
{ "mode": "remove_discussion", "discussion_id": "<uuidv7>" }
```

Teff removes the inline marker and the footnote definition. If the next
definition needs the blank-line separator, Teff keeps it. Otherwise, Teff
removes it. The Markdown body and all other discussions stay byte-for-byte
intact. The receipt `target` is the discussion ID.

Preconditions and behavior:

- The target discussion ID must exist uniquely in the document; missing targets
  fail with `recovery_target_not_found`.
- The document must not contain ambiguous boundaries, malformed or
  unparseable metadata, invalid UTF-8, or marker/definition association errors;
  those are refused with `malformed_xml_recovery` or
  `invalid_recovery_request`.
- The target's marker and definition spans must be unambiguous and must not
  overlap other markers or definitions.
- After removal, Teff re-parses the result. It must be fully valid with no
  diagnostics and no quarantine, and the target discussion must be absent. If
  another corrupt discussion remains, the result is not clean and removal is
  refused.
- No audit event is added; the removed record and its history are gone from the
  file. The rest of the document, including other discussions' bytes, stays
  unchanged.

## Mode 3: accept current bytes

UI label: **Accept current bytes for discussion (audit event)**
(`accept_current_bytes`).

```json
{ "mode": "accept_current_bytes", "discussion_id": "<uuidv7>" }
```

Teff accepts the current canonical fields of one root-corrupt discussion. It
appends a `recover` event with a fresh UUIDv7 event ID, the request actor and
reason, and a UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`), then recomputes the
discussion's Merkle root and rewrites that discussion's definition block in
canonical form. The receipt `target` is the discussion ID.

Preconditions and behavior:

- Only a discussion whose Merkle root is already mismatched (corrupt) is
  eligible. If the root is already valid, recovery is refused with
  `invalid_recovery_request` ("root is already valid; recovery is not needed").
- Malformed XML, invalid or non-canonical XML structure, invalid anchor or
  summary, ambiguous boundaries, association errors, and invalid UTF-8 are
  refused. `accept_current_bytes` does not fix malformed metadata; it only
  accepts structurally parseable fields whose root is wrong.
- The target discussion and its marker/definition spans must be unambiguous.
- Only the target definition block is replaced; bytes before and after it stay
  unchanged. Other discussions remain intact.
- The `recover` event appears in the discussion's event history and timeline,
  and its summary reflects the recovery. The appended event is unsigned and uses
  the same actor-label model as other Teff events.
- After recomputation the target root must match and no structural issue may
  remain. Other independent root mismatches in the document may still require
  separate recovery calls.

Use this mode when the metadata structure is intact and you have reviewed the
current fields, and you want an audit trail of accepting them. Use
`remove_discussion` if you want to delete the damaged discussion, or
`restore_from_commit` if the current bytes are malformed or untrusted.

## Receipt

A successful `recover_document` call returns both the updated document view and
a receipt:

- `mode`: the explicit mode object that was applied;
- `target`: the commit or discussion ID targeted;
- `actor` and `reason`: the supplied values;
- `remaining_quarantine`: the quarantine state after recovery, including
  `affected_discussions`, `commit_blocked`, `ordinary_writes_disabled`,
  `preserved_raw_document`, and `spans`.

The desktop UI displays the receipt as **Recovery receipt** with mode, target,
actor, reason, remaining quarantine summary, any remaining spans, and remaining
affected discussions. A successful recovery of an isolated issue reports no
remaining quarantine.

## Safeguards and refusals

- **No default mode.** Mode omission or an unknown mode is rejected before any
  write. The MCP schema has no default for `mode`; the UI requires an explicit
  selection.
- **Current content token required.** If the file changed since the token was
  computed, recovery fails with `stale_content_token` and the file stays
  unchanged. Reload the document and retry with the new token.
- **Non-empty actor and reason.** Whitespace-only values fail with
  `invalid_recovery_request`.
- **Validation before writing.** Every mode builds the candidate bytes in memory
  and validates the result before the atomic replacement. Refusals preserve the
  original bytes and quarantine state.
- **Atomic write.** Teff uses an atomic temporary-file replace with parent
  directory synchronization where supported. If the write fails (for example a
  read-only directory), recovery returns `atomic_write_error` and leaves the
  original file bytes intact.
- **Advisory document lock.** A concurrent Teff writer holding the document lock
  causes `locked`; no write occurs.
- **No signature or identity guarantee.** Recovery receipts and audit events are
  not signed. Git commit signing remains external and signs the eventual commit
  snapshot, not the recovery action itself.

Typical refusal codes:

| Code | Meaning |
|---|---|
| `invalid_recovery_request` | Missing/empty actor or reason, missing/unknown mode, ambiguous boundaries refused, target not eligible, or intact root for accept |
| `malformed_xml_recovery` | Malformed XML or metadata refused by remove/accept recovery |
| `recovery_target_not_found` | Discussion ID not present |
| `invalid_restore_target` | Empty/missing/invalid commit, document outside the repo, historical path missing/non-regular, or historical bytes invalid |
| `stale_content_token` | Content token does not match current bytes |
| `locked` | Another writer holds the document lock |
| `atomic_write_error` | Final atomic replacement failed; original bytes preserved |

## Recovering a multiple-corruption document

Recovery operates on one discussion or replaces the whole file from a commit.

- If several discussions have mismatched roots, `accept_current_bytes` can fix
  them one at a time because each call updates only its target definition and
  checks that target's root; the view may remain invalid with remaining
  quarantine until the next discussion is accepted.
- `remove_discussion` requires the document to be clean after the removal, so it
  refuses while another invalid discussion remains. Accept or otherwise repair
  the other records first, or restore the whole document from a known-good
  commit.
- Malformed XML or ambiguous boundaries cannot be fixed with
  `accept_current_bytes` or `remove_discussion`; restore from a valid commit or
  repair the file outside Teff with care.

## After recovery

Recovery only updates the working file. It does not validate unrelated files,
stage, sign, or commit. After recovery:

1. Reload the document in the desktop app (the UI applies the returned view
   automatically) or call `reload` through MCP when using the service directly.
2. Run `teff check --strict <path>` and confirm exit code 0.
3. Review the resulting body and discussions.
4. Commit with **Commit signed** or `git_commit_signed` if the change should be
   recorded in Git. The post-recovery commit still needs the expected HEAD and
   current document content token.

See [Troubleshooting](troubleshooting.md) for diagnosing the underlying
diagnostic kinds before choosing a recovery mode.
