# Integrity, Merkle roots, quarantine, and validation

Teff separates three cryptographic values:

1. **Fragment SHA-1 (`Sha1Digest` / `fragment_sha1`)** — raw SHA-1 of the UTF-8
   bytes selected backward from a marker endpoint in body `B`.
2. **Per-discussion Merkle root** — SHA-1 over domain-separated canonical leaves
   for one discussion, stored in that footnote's `root` XML attribute. There is
   no shared Teff root for the document.
3. **Content token (`teff_service::types::ContentToken`)** — lowercase SHA-1 of
   the exact raw file bytes, used only for optimistic concurrency at the service
   boundary.

All three use SHA-1 under D11. SHA-1 is not collision-resistant against a
determined attacker, and any writer can recompute an unkeyed Merkle root.

## SHA-1 and Merkle primitives (`teff-merkle`)

`crates/teff-merkle/src/lib.rs` defines:

- `SHA1_BYTES = 20`, `SHA1_HEX_LEN = 40`.
- `Sha1Digest([u8; 20])` with `from_bytes`, `as_bytes`, `to_bytes`, `to_hex`
  (canonical lowercase 40 hex characters), `from_hex`/`from_hex_lower` (exactly
  40 lowercase hex characters).
- `digest_bytes(bytes)` — raw `SHA1(bytes)`.
- Domain bytes: leaf `0x00`, node `0x01`, empty `0x02`.
- `leaf_hash(payload)` — `SHA1(0x00 || u64_be(payload.len()) || payload)`.
  The length prefix prevents concatenation ambiguity between adjacent leaves.
- `node_hash(left, right)` — `SHA1(0x01 || left_bytes || right_bytes)`.
- `merkle_root(leaves)` — for ordered leaf payloads:
  - empty input returns `digest_bytes([0x02])` (`SHA1(0x02)`);
  - otherwise hash each leaf with `leaf_hash`, then repeatedly pair adjacent
    nodes with `node_hash`; an odd final node at any level is promoted unchanged
    and never duplicated;
  - return the single remaining digest.
- `verify_root(leaves, expected)` — equality with `merkle_root(leaves)`.

These formulas are tested with known SHA-1 vectors, one/two-leaf trees, odd and
even promotion, leaf order sensitivity, length-prefix ambiguity prevention, and
internal/leaf changes.

## Per-discussion leaf framing (`teff-core::document`)

Constants:

- `TEFF_REVIEW_SCHEMA = "teff-review"`, `TEFF_REVIEW_SCHEMA_VERSION = 1`.
- `SCHEMA_LEAF_DOMAIN = b"teff/discussion/schema/v1\0"`
- `DISCUSSION_ID_LEAF_DOMAIN = b"teff/discussion/id/v1\0"`
- `SUMMARY_LEAF_DOMAIN = b"teff/discussion/summary/v1\0"`
- `ANCHOR_LEAF_DOMAIN = b"teff/discussion/anchor/v1\0"`
- `EVENT_LEAF_DOMAIN = b"teff/discussion/event/v1\0"`

`tagged_leaf(domain, payload)` concatenates the domain bytes and payload.
`canonical_discussion_leaves(discussion_id, occurrence, summary, anchor, events)`
produces leaves in this fixed order:

1. `schema_leaf(1)`:
   `SCHEMA_LEAF_DOMAIN || TEFF_REVIEW_SCHEMA.as_bytes() || u32_be(1)`.
2. `discussion_id_leaf(discussion_id)`:
   `DISCUSSION_ID_LEAF_DOMAIN || discussion_id.as_bytes()` (16 raw UUID bytes).
3. `summary_leaf(summary)`:
   `SUMMARY_LEAF_DOMAIN || summary_utf8_bytes`.
4. `anchor_leaf(occurrence, anchor)`:
   `ANCHOR_LEAF_DOMAIN || occurrence.as_bytes() || u64_be(anchor.byte_length) ||
   anchor.expected_sha1.as_bytes()`.
   The absolute `marker_endpoint` is **not** included.
5. One `event_leaf(event_xml_bytes)` per event in canonical order:
   `EVENT_LEAF_DOMAIN || canonical_event_xml_bytes`.
   In `teff-format`, events are ordered by ascending canonical UUIDv7 id string
   (`ordered_events`) and each event's canonical bytes are
   `<name attr="..."></name>` with attributes in source order. In core,
   callers supply event leaf payloads in the order they intend to bind.

`discussion_root(leaves)` calls `merkle_root`; `verify_discussion_root` calls
`verify_root`. `DiscussionRecord::is_intact` also verifies the fixed leaf
structure: at least four leaves, leaf 0 equals schema leaf v1, leaf 1 equals the
id leaf for its id, leaf 2 starts with the summary leaf domain, leaf 3 equals
the anchor leaf for `(occurrence, anchor)`, and every later leaf starts with the
event leaf domain. Thus a canonical record with zero events has four leaves.

The stored root attribute is never part of its own leaves. `Discussion::compute_root`,
`leaf_bytes`, `stored_xml`, and `protected_xml` implement the format-side
projection; `stored_xml` includes `root`, while `protected_xml` omits only that
attribute.

## Root computation and update rules

- **Per-discussion isolation.** Each footnote has its own root. Updating
  discussion A changes only A's canonical leaves/root; B's record bytes and root
  are unchanged. `apply_accepted_effect` and `edit_record` replace only the
  target record.
- **Marker endpoint movement.** External insertion before a selection can move
  the marker endpoint while the selected fragment `B[end - n : end]` remains
  identical; because the endpoint is excluded from leaves, the root and intact
  status remain valid. Similarly, `apply_accepted_effect` shifts later records'
  `marker_endpoint` by the splice delta without changing their leaves or roots,
  including corrupt and desynchronized followers.
- **Intentional mutation.** Updating protected payload (summary, anchor length/
  digest, occurrence, id, events, event attributes) requires recomputing the
  root. Service mutations rebuild the discussion through `Discussion::new`,
  which sorts events, computes the root, and writes canonical XML. `encode`
  refuses to emit a discussion whose stored root differs from the computed root.
- **Merges.** `teff-merge` derives merged discussions from merged fields/events
  and computes new roots; it does not reuse one input's root blindly when
  semantic fields change. Clean merge tests assert recomputed roots.
- **Corrupt roots.** A wrong stored root yields `root_valid = false`, health
  `Bad`, a `RootMismatch` diagnostic on the metadata span, a quarantine region
  covering the full definition span, and invalid document status. The wrong
  root is preserved verbatim; parsing never silently repairs it.

## Health classification and validation

For a parsed record, `ParsedDiscussion::health`:
- `Bad` when the stored root is invalid;
- otherwise `Clean` when the target status is `Synced`;
- otherwise `Desync` when the target status is `StaleTarget`.

Core `DiscussionRecord::health(body)` mirrors this with `Corrupt`, `Clean`,
`Desynchronized` using `RecordHealth` in `teff-core`.

`Document::is_valid()` in `teff-format` is true only if structure is valid, there
are no diagnostics, quarantine is empty, and every discussion root is valid.
Target desynchronization alone is valid.

Core `Document::valid()` is false for `Ambiguous`; for `Parsed` it requires
`structure_ok` and all records intact. `has_stale()` checks intact records that
are not synchronized. `ValidationReport::outcome()` classifies:

- `Clean` — valid and no desynchronized records;
- `Desynchronized { discussions }` — valid with stale targets;
- `Invalid { corrupt, ambiguous, structure_ok }` — any corruption/ambiguity/
  structure failure.

## Desynchronization versus corruption

- **Desynchronization (INT-04).** Metadata and root are intact, but the current
  selected fragment does not match the stored expectation (digest differs, or
  selection bounds/UTF-8 boundary guards fail). Reading remains possible. The
  stored expectation is never rewritten. Applying an accepted effect to that
  target is refused with `DesynchronizedTarget`; commit remains allowed because
  `commit` checks validity, not synchronization. `teff check` reports a
  desynchronization warning by default (exit 0) and fails under `--strict`
  (exit 1).
- **Corruption (INT-03).** Broken XML/structure, invalid associations, failed
  roots, duplicate/orphan markers or definitions, ambiguous boundaries, or
  invalid UTF-8. Corrupt or ambiguous documents fail checks in both modes and
  block commits of the affected document. Corrupt target edits are refused and
  preserved.
- **Ambiguous boundaries.** A document with `AmbiguousBoundary` or
  `InvalidUtf8` is mapped by the service to core `Document::Ambiguous { raw }`.
  Ordinary writes and commits are refused; all raw bytes are preserved. Other
  structural failures or invalid ids mark `structure_ok = false`, also disabling
  ordinary writes.
- **Isolated corrupt records.** A record with a root mismatch or record-specific
  diagnostic remains in the parsed document with `well_formed`/`marker_ok`
  flags. Unrelated clean records can still be edited (if the edit does not touch
  quarantined bytes or violate transition checks), and the corrupt record's
  exact bytes and root are preserved. The document as a whole cannot commit
  until recovery.

`teff-service::LoadedDocument` builds core state from format output:

- `AmbiguousBoundary` or `InvalidUtf8` diagnostics produce
  `CoreDocument::Ambiguous`.
- `RootMismatch` is excluded from structural invalidation and marks the record
  corrupt via format `root_valid`/record flags.
- Diagnostics with a parseable `discussion_id` mark that record's `marker_ok`
  false/invalid; diagnostics without an id set `structure_ok = false`.
- Malformed marker/definition associations without a parsed record produce
  placeholder corrupt records with fallback occurrence
  `0190a5e0-0000-7000-8000-000000000000`, empty leaves/default root, and
  `unresolved = true`.
- `validate_transition` reparses prepared output and rejects mutations that
  introduce/reorder/change diagnostics, alter quarantine region count, or alter
  quarantined byte slices. It also requires new bytes to remain valid when old
  diagnostics were empty.

## Quarantine semantics and edit barriers

`teff-core::Document::quarantine()` returns:

- ambiguous raw document: `preserved_raw_document = Some(raw)`,
  `commit_blocked = true`, `ordinary_writes_disabled = true`;
- `!structure_ok`: all record ids affected/preserved, `commit_blocked = true`,
  `ordinary_writes_disabled = true`;
- otherwise: corrupt records affected/preserved, `commit_blocked = true` if any,
  `ordinary_writes_disabled = false`.

`teff-service` exposes a `QuarantineView` with affected discussion ids,
`commit_blocked` (also true when core document invalid),
`ordinary_writes_disabled`, `preserved_raw_document` boolean, and raw quarantine
spans/kinds.

Service edit checks:

- `ensure_not_ambiguous` rejects mutations on ambiguous documents.
- `ensure_span_not_quarantined` / `ensure_raw_point_not_quarantined` reject
  edits overlapping or inserting into quarantine regions.
- `ensure_body_range_not_quarantined` maps body-relative ranges back through
  markers/footer and rejects overlap with non-footer quarantine regions.
- `direct_edit`, `add_comment`, `add_suggestion`, `reattach`, and apply validate
  UTF-8 boundaries and quarantine boundaries; they preserve raw footer bytes and
  revalidate the transition.
- A corrupt target record is refused by core `edit_record`/
  `apply_accepted_effect` (`CorruptTarget`) and by service `prepare_*` checks.

Commit eligibility (`State::commit` and `TeffService::git_commit_signed`) requires
current revision/content token, non-ambiguous, `structure_ok`, and all records
intact. Desynchronized but intact records may commit. `git_commit_signed` also
requires branch `main`, expected HEAD, and valid document bytes; a Git signature
cannot make invalid Teff metadata valid.

## Offline check (`teff check`)

`teff-core::ci` defines `CheckStatus::{Ok, Invalid, Unreadable}` with ranks
0, 1, 2 and `max` selecting higher severity. `file_status(document, strict)`
returns `Invalid` when `!valid` or when `strict && has_stale`, otherwise `Ok`.
`item_status` maps unreadable input to `Unreadable`. `aggregate_status` folds
with `max` starting at `Ok`; `ci_status(inputs, strict)` returns `Unreadable`
for an empty input list, otherwise aggregates all item statuses.

`TeffService::check_paths` reads each path independently, loads documents, and
returns `CheckReport { strict, status, code, files }`. File diagnostics include
format diagnostics plus a warning `DesynchronizedTarget` for every root-valid
stale target. Unreadable files get a `ReadError` diagnostic. Reading errors do
not abort other paths; unreadable dominates the aggregate. `teff-cli` prints
each file's status and sorted diagnostics and exits with the report code
(0/1/2). It never writes, repairs, rehashes, signs, or commits.

Open threads, pending suggestions, plain Markdown, and clean unresolved records
pass both modes. Desync only fails `--strict`. Invalid metadata, broken
associations, orphan/duplicate markers, ambiguity, invalid UTF-8, malformed XML,
and Merkle mismatch fail both modes.

## Explicit recovery

Recovery has no default mode. `teff_service::recover_document` requires:

- current `ContentToken` (stale token refused before write);
- non-empty trimmed `actor` and `reason`;
- one explicit `RecoveryMode` variant.

The request is deserialized with a required tagged `mode`; missing/empty mode or
invalid shape fails deserialization/tool validation.

Modes:

1. **`RestoreFromCommit { commit }`** — requires non-empty commit, document inside
   a Git worktree, readable historical blob via `Git::read_document_bytes`, and
   the historical bytes must parse valid (`Document::parse(...).is_valid()`).
   The document is overwritten atomically with those bytes; target in receipt is
   the commit.
2. **`RemoveDiscussion { discussion_id }`** — calls
   `Document::recover_remove`: requires unambiguous structural/diagnostic
   context, unique discussion and marker association, then removes only the
   marker, definition block and any separator unique to that block.
   Teff parses the result again. The body must match the original bytes.
   The result must be valid, without diagnostics, quarantine or the target
   discussion. Teff refuses malformed XML, ambiguous boundaries, orphan
   associations and missing targets.
3. **`AcceptCurrentBytes { discussion_id }`** — builds a `teff-event` with fresh
   event id, `kind="recover"`, actor, reason, and a UTC timestamp
   (`YYYY-MM-DDTHH:MM:SSZ` generated by the service), then calls
   `Document::recover_accept_current`. That operation refuses intact roots
   (`NoCorruption`), malformed metadata, ambiguous boundaries, invalid audit
   events/id collisions, and association failures; appends the audit event,
   recomputes the root over existing canonical fields, replaces only the target
   definition span, and verifies the reparsed root is valid with the same
   discussion fields and definition start.

On success the service performs `atomic_write`, reloads the document, and
returns `RecoveryView { document, receipt }`. The receipt records mode, target,
actor, reason, and remaining quarantine. Refusals leave bytes and quarantine
unchanged. `teff-mcp` tool `recover_document` validates the same inputs and
returns the receipt; the desktop `recoveryForm.ts` rejects missing mode, actor,
or reason before invoking the backend.

## Git history oracle

The scenario test `crates/teff-scenarios/tests/history_oracle.rs` compares a
trusted base blob with the current document. It reads the base blob through
`Git::read_document_bytes`.

- Whole marker and footnote deletion leaves no current discussion or marker.
  The history observation records deletion, not current-file corruption.
- Identical-fragment marker movement preserves the discussion ID, root,
  expected digest, byte count, and clean synchronized status. The oracle
  records movement, not desynchronization.
- Consistent unsigned root recomputation preserves current validity while the
  protected payload or root differs from the base snapshot. A signature does
  not establish authorship or authenticity.

A history observation does not change current-file classification. A remaining
valid document returns code 0 in both check modes after deletion. Marker
movement with identical selected bytes remains clean and synchronized. A
consistent unsigned root recomputation remains valid, but it does not establish
authorship or authenticity.

Git signatures remain external to Teff. Signature verification applies to a commit
snapshot, not each review event. The caller must choose a trusted commit and
must not treat a signature as proof of review-event authorship.

## Limitations and threat model

- **SHA-1 collisions.** SHA-1 is used by approved decision D11. It is not
  collision-resistant against a determined attacker; equal roots are treated as
  evidence of collision only in the abstract model (`Merkle.collision_of_same_root`
  derives an occurring-input collision from distinct trees with equal roots, not
  global injectivity).
- **Unkeyed roots.** Any writer can recompute a root after editing protected
  metadata. Consistency checks detect accidental or non-recomputed changes, not
  malicious rewrites.
- **Whole-unit deletion.** Deleting both an inline marker and its complete
  footnote definition leaves a valid document with fewer discussions. A
  current-file check cannot prove historical absence; a trusted earlier Git
  snapshot/history is required to expose the deletion. Current checks do not
  classify such a remaining file as corrupt or desynced.
- **Identical-fragment marker movement.** The anchor binds only byte length and
  fragment SHA-1. Moving a marker between two occurrences of identical selected
  bytes (fixture `marker-move.md`) produces the same valid status and root; it is
  not reported as desync. Git history comparison is needed to detect movement.
- **Git signatures.** Git signs the commit snapshot externally (`git commit -S`).
  A valid signature does not prove who authored each review event, that the
  author used Teff, or that metadata is valid. Teff embeds no standalone
  signatures.
- **Actor labels.** `actor` values are caller-supplied labels, not
  authenticated identities.
- **Recovery scope.** Recovery is explicit and local to one document/operation;
  it does not fetch or validate remote branch protection, and
  `restore_from_commit` accepts any readable valid historical document revision
  in the worktree's Git history (caller must choose a trusted commit).
- **Lean model gaps.** Parser/renderer correctness, UTF-8 boundary validation,
  collision resistance, whole-pair deletion, Git signature/history, and concrete
  recovery mechanics are abstract or unmodeled; see `docs/verification.md`.
