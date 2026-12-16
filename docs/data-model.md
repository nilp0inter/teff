# Teff data model

This document describes the core domain types, the document/source model, the
body and selection model, review history objects, and the mapping between
in-memory models and the Markdown/XML format.

## Identifiers and revisions

`teff-core::ids` defines:

- `ActorId(String)` — opaque caller-supplied attribution label. No
  authentication or authorization is implied.
- `DiscussionId`, `EventId`, `OccurrenceId`, `VersionId` — strict UUIDv7
  wrappers. `parse`/`FromStr` require exactly 36 characters, canonical lowercase
  hyphenated hex at positions 8, 13, 18, and 23, UUID version 7, and RFC 4122
  variant. `new_v7()` generates a fresh UUIDv7. Ordering compares raw 16-byte
  UUIDs. `as_bytes()` returns those 16 bytes for canonical leaves.
- `Revision(u64)` — optimistic revision counter for the pure core state, with
  `ZERO`, `new`, `value`, and `next`. `teff-service` reloads documents from
  bytes with `Revision::ZERO`; the service-level concurrency guard is
  `ContentToken` in `teff-service::types` (lowercase SHA-1 hex of raw bytes), not
  `Revision`.

`IdParseError` reports invalid length, hyphen separator, lowercase hex, version
7, or RFC 4122 variant failures.

## Body, anchor, and selection

`teff-core::body` defines:

- `Body(Vec<u8>)` — body bytes `B`, after Teff elements are removed. `len`,
  `is_empty`, `as_bytes`, `into_bytes`, and `is_utf8_boundary` (true only if the
  entire body is valid UTF-8 and `index` is a scalar boundary).
- `Anchor { marker_endpoint: usize, byte_length: usize, expected_sha1: Sha1Digest }`
  — a backward selection ending at the marker endpoint in `B`.
  `Anchor::for_fragment(endpoint, fragment)` stores the fragment length and raw
  SHA-1.
- `SelectionError`: `EndpointOutOfBounds`, `LengthExceedsEndpoint`,
  `StartNotUtf8Boundary`, `EndpointNotUtf8Boundary`.
- `SpliceError`: `Selection(SelectionError)` or `DigestMismatch { expected, actual }`.
- `Spliced { body, anchor }`.
- `guarded_splice(body, anchor, replacement)` — computes the selection, verifies
  the current fragment's SHA-1 equals `expected_sha1`, then replaces only the
  selected slice. The new body is prefix + replacement + suffix, and the new
  anchor uses `Anchor::after_replacement(start, replacement)` (endpoint at
  `start + replacement.len()`, length `replacement.len()`, digest of replacement).

`Anchor::selection_start` checks that `marker_endpoint <= body.len()`, handles
`byte_length == 0` by returning the endpoint (the format parser separately
requires UTF-8 char boundaries for stored anchors), rejects `byte_length >
marker_endpoint`, computes `start = marker_endpoint - byte_length`, and requires
both `start` and `marker_endpoint` to be UTF-8 scalar boundaries in valid UTF-8.
`selected`, `selected_range`, `actual_sha1`, and `is_synced` use this backward
guard. The selection is `B[end - n : end]`; no absolute position, surrounding
context, or body-wide digest is stored in the anchor.

`guarded_splice` never partially applies: any selection or digest failure leaves
the input `Body` unchanged.

## Projection elements

`teff-core::projection` provides an abstract element model:

- `DocElement::{Byte(u8), Marker, Footnote { summary, metadata }}`
- `PublicElement::{Byte(u8), Marker, Summary(Vec<u8>)}`

`body_bytes` outputs only `Byte` elements. `public_projection` maps markers and
summary bytes, dropping metadata. `map_hidden_metadata` rewrites only hidden
metadata and leaves bytes, markers, and summaries intact.

## Format document model

`teff-format::document::Document` is the parsed view of exact raw bytes:

- Private fields: `raw`, `body`, `markers`, `discussions`, `diagnostics`,
  `quarantine`, `structure_valid`.
- `parse(raw)` never repairs or normalizes. `to_bytes()` returns the original
  `raw`; `raw()` is the same slice.
- `body()` returns `B`. `markers()` returns `Marker { id, label, span,
  body_offset }` in source order, where `body_offset` is the marker endpoint in
  `B`.
- `discussions()` returns `ParsedDiscussion` records sorted by id.
  `ParsedDiscussion` contains: `id`, `occurrence`, `summary`, `anchor`
  (endpoint in `B`, byte length, expected SHA-1), ordered `events`, `stored_root`,
  `computed_root`, `root_valid`, `protected_leaves`, `canonical_stored_xml`,
  `marker_span`, `definition_span`, `metadata_span`, `target_status`,
  `observed_selected_bytes`, `observed_sha1`.
- `health()` maps `root_valid`/target status to `RecordHealth::{Clean, Desync,
  Bad}`.
- `to_discussion()` converts back to an editable `Discussion` without repairing
  a mismatched stored root.
- `public_markdown()` removes only the `metadata_span` ranges (`<details>`
  block) from raw bytes, retaining markers, summaries, ordinary Markdown, and
  untouched quarantined regions.
- `diagnostics()` returns `Diagnostic { kind: DiagnosticKind, span,
  discussion_id: Option<String>, message }`.
- `quarantine()` returns `QuarantineRegion { span, kind }`.
- `structure_valid()` is false when structural parsing failed.
- `is_valid()` requires `structure_valid`, no diagnostics, no quarantine, and
  every discussion record `root_valid`. A desynchronized target (stale selection
  with intact metadata) is valid.

`TargetStatus` is `Synced` or `StaleTarget`; `RecordHealth` is `Clean`, `Desync`,
or `Bad`.

## Core document state

`teff-core::document` defines the pure domain model:

### DiscussionRecord

Fields: `id: DiscussionId`, `occurrence: OccurrenceId`, `anchor: Anchor`,
`leaves: Vec<Vec<u8>>`, `root: Sha1Digest`, `well_formed: bool`, `marker_ok:
bool`, `unresolved: bool`.

Constructors `clean` and `clean_with_events` build canonical discussion leaves
(schema, discussion id, summary, anchor+occurrence, ordered event leaves) and
compute the root. `with_root` injects a stored root for tests/validation.
`is_intact()` requires `well_formed && marker_ok`, at least four leaves,
leaf 0 equal to schema leaf version 1, leaf 1 equal to the discussion-id leaf,
leaf 2 starting with the summary leaf domain, leaf 3 equal to the
anchor+occurrence leaf, all later leaves starting with the event leaf domain,
and Merkle verification against `root`. `actual_sha1`/`is_synced` use the anchor
against a `Body`. `health(body)` returns `Corrupt`, `Clean`, or `Desynchronized`.

### Document and State

`Document`:

- `Ambiguous { raw: Vec<u8> }`
- `Parsed { body: Body, records: Vec<DiscussionRecord>, structure_ok: bool }`

`Document::valid()` is false for ambiguous documents; for parsed documents it
requires `structure_ok` and all records intact. Synchronization is deliberately
excluded. `has_stale()` is true when any intact record is not synced with the
body. `validation_report()` builds a `ValidationReport { structure_ok,
ambiguous, corrupt, desynchronized, clean }` of discussion IDs; `outcome()`
returns `ValidationOutcome::{Clean, Desynchronized { discussions }, Invalid {
corrupt, ambiguous, structure_ok }}`. `quarantine()` returns a `Quarantine`:

- ambiguous: no affected IDs, no preserved record list, `preserved_raw_document
  = Some(raw)`, `commit_blocked = true`, `ordinary_writes_disabled = true`;
- parsed with `!structure_ok`: all record IDs affected, all records preserved,
  `commit_blocked = true`, `ordinary_writes_disabled = true`;
- parsed with structure ok: corrupt records listed/preserved, `commit_blocked =
  !corrupt.is_empty()`, `ordinary_writes_disabled = false`.

`State { revision: Revision, doc: Document }` operations:

- `add_record(expected_revision, next)` — checks revision, parsed/not ambiguous,
  structure ok, no duplicate discussion id, next intact, and next synced with
  current body; appends and increments revision.
- `edit_record(expected_revision, next)` — checks revision, parsed, structure ok,
  next intact, target exists, and current target intact; synchronization of the
  target is **not** required. Replaces only the matching record.
- `apply_accepted_effect(expected_revision, history, target)` — checks revision,
  parsed, structure ok, target exists/intact/synced; refuses opposed verdicts in
  the target occurrence (`UnsettledPolicy::OpposedVerdicts`); requires a unique
  accepted effect (`Conflict` if several, `NoAcceptedEffect` if none); refuses
  application across a non-empty partially overlapping selected range of another
  record (`UnsettledPolicy::PartialOverlapApplication`); returns unchanged state
  when the current selected fragment already equals the effect at the same
  length; otherwise `guarded_splice`, updates the target anchor, anchor leaf
  (leaf index 3), and root, shifts `marker_endpoint` of later records whose
  endpoint is `>= target_range.end` by the byte delta (including corrupt and
  desynchronized records), and increments revision. Other leaves and roots are
  unchanged.
- `commit(expected_revision)` — checks revision, rejects ambiguous documents,
  structure failures, and any corrupt record (`CorruptDocument`), but accepts
  desynchronized intact records; returns state with incremented revision.
- `publication_cleanup()` — always refuses with
  `UnsettledPolicy::CleanupVersusReply`.
- `explicit_recovery()` — always refuses with `UnsettledPolicy::RecoveryPolicy`;
  the concrete recovery protocol is implemented by `teff-format::Document`
  recovery methods and `teff-service::recovery::recover_document`.

`RefusalReason` covers stale revision, ambiguous document, structure invalid,
target not found, duplicate discussion, corrupt target, invalid next record,
corrupt document, desynchronized target, conflict, and no accepted effect.
`DomainError` is `Refused(RefusalReason)` or `Unsettled(UnsettledPolicy)`.
`UnsettledPolicy` includes partial overlap, opposed verdicts, cleanup versus
reply, recovery policy, and missing common-base provenance.

## Review domain model

`teff-core::review` is a pure event/history algebra:

- `Effect(Vec<u8>)` — replacement bytes.
- `DecisionKind::{Accept, Reject, Withdraw}`.
- `ProposalVersion { id: VersionId, thread: DiscussionId, revision: Revision,
  occurrence: OccurrenceId, anchor: Anchor, effect: Effect }` — an exact,
  immutable proposal version. Its anchor and effect belong to the version and do
  not inherit a later discussion anchor.
- `ProposalDraft` — mutable author/thread/revision/occurrence/anchor/effect/reason
  builder; `submit(event_id, version_id)` creates an immutable `SubmittedEvent`.
- `Resolution { thread, seen_replies: BTreeSet<EventId> }` — records reply event
  IDs observed at resolution time.
- `ReviewAction::{Propose { version, reason }, Reply { thread, body }, Resolve {
  resolution }, Decide { version, decision, seen_versions }}`.
- `SubmittedEvent { id, actor, action }` — private fields, immutable after
  construction, with constructors `propose`, `reply`, `resolve`, `decide`.
- `History { events: BTreeMap<EventId, SubmittedEvent> }` — keyed event set.
  `insert` is idempotent for an identical event at the same id and returns
  `HistoryError::EventIdCollision` for different content. `union` is the
  event-set union and reports conflicting ids.

History queries:

- `proposal_verdict(version)`: only decisions whose stored `version` equals the
  exact `ProposalVersion` count. No decisions → `Pending`; one decision kind →
  `Decided(kind)`; multiple kinds → `Opposed(BTreeSet<DecisionKind>)`.
  `is_decided` and `is_rejected` are exact-version queries.
- `accepts_after(accepted, seen_target)`: there is an accept decision for
  `accepted` whose `seen_versions` contains `seen_target`.
- `is_superseded(version)`: true when the version was proposed, is not decided,
  and some accepted version has the same occurrence, a different effect, and
  `accepts_after(accepted, version)`. Supersession is derived and does not
  create a rejection event.
- `accepted_effects(occurrence)`: distinct effects with at least one accept
  decision at that occurrence.
- `accepted_contributors(occurrence, effect)`: actor set of accept decisions for
  that occurrence and effect. `has_accepted` checks non-emptiness.
- `conflict(occurrence)`: `Some(Conflict { occurrence, effects,
  contributors })` when at least two distinct accepted effects exist at the
  occurrence; `sole_applicable_effect` returns `Some(effect)` only when exactly
  one effect is accepted.
- `find_opposed_verdict_in_occurrence(occurrence)`: first proposed/decided
  version in that occurrence whose verdict is `Opposed`.
- `replies_for(thread)` and `thread_status(thread)`: computes the set of reply
  events for the thread; `Resolved` if some resolution for that thread includes
  every current reply id, `Reopened` if a resolution exists but does not cover
  all current replies, otherwise `Open`. An unseen same-thread reply reopens;
  other-thread replies do not affect the thread, even with a shared occurrence.
- `CommonBase { revision, history }`, `MergeResult { base_revision, history }`.
  `merge_from_common_base` requires every base event to be present identically in
  both branch histories, then unions them. `merge_without_common_base` always
  returns `Err(UnsettledPolicy::MissingCommonBaseProvenance)`. Common base is
  caller-supplied; independence between branches is not checked or modeled.

## Format event mapping in the service

`teff-service::document` decodes format event elements into `SubmittedEvent`s
using a global map of proposal versions discovered across discussions:

- `kind="comment"` and `kind="reply"` map to `SubmittedEvent::reply` with
  `actor` and `text` (or `body`) attributes; a missing actor becomes `"unknown"`.
- `kind="propose"` requires proposal fields `version`, `revision`, `bytes`,
  `sha1`, `replacement`; `occurrence`, `actor`, and optional `reason` are
  additional attributes. Missing event `occurrence` falls back to the containing
  discussion's occurrence. The proposal version's anchor stores only byte length
  and digest (endpoint `0`).
- `kind="resolve"` maps to a resolution with `seen` as a comma-separated list of
  reply event ids.
- `kind="decide"` or `kind="decision"` maps to a decision using
  `target_version`, `decision` (`accept`/`reject`/`withdraw`), `actor`, and
  comma-separated `seen_versions`.
- `kind="reattach"` and `kind="recover"` are retained in XML/protected leaves
  and shown in views/UI, but are not mapped to a `SubmittedEvent`; unknown event
  kinds are likewise preserved in XML and ignored by the core history mapper.
- Other event attributes are preserved verbatim in order as ordered
  `(name, value)` pairs (`EventElement`), including custom `teff-*` elements
  and attributes.

The service regenerates the visible summary after service mutations and on
merge-derived summaries via `summary_for_events`: it selects the event with the
lexicographically greatest UUIDv7 id and formats comment/reply/propose/decide/
resolve/reattach/recover/default text, sanitized to one line and at most 100
characters plus `...`. If there are no events, the summary is `"Discussion"`.
Because display summaries are part of the protected leaf data, changing the
computed summary updates that discussion's root.

Proposal target snapshots are stored in the proposal event's `version`,
`revision`, `bytes`, `sha1`, and `replacement` attributes. A later target edit or
reattach does not rewrite prior proposal fields; decisions remain bound to exact
version IDs.

## Persistence model

- **Raw bytes are authoritative.** Parsing preserves all bytes; public view,
  body projection, and metadata removal are computed views, not rewrites.
- **Content token.** `ContentToken` is SHA-1 of the exact file bytes. It is
  used for optimistic concurrency and error details; it is distinct from the
  per-discussion Merkle root.
- **No hidden normalization.** External edits to ordinary Markdown remain in
  the file. External edits inside a selected fragment leave stored anchor
  metadata unchanged, producing desynchronization rather than a rewrite.
- **Service view state.** `DocumentView.revision` comes from the freshly loaded
  core state and starts at zero per load; mutations report the new file's view
  after reload. Client concurrency should use `content_token`.
- **Locking/atomicity.** Per-document mutation reloads under an advisory lock,
  verifies the content token, validates the prepared byte transition, and uses
  an atomic replacement with parent-directory sync. See
  `docs/architecture.md`.

## Modeling limits

- SHA-1 is used for fragment digests and discussion roots; it is not
  collision-resistant against a determined attacker, and any writer can
  recompute an unkeyed root.
- An anchor stores only a backward byte count and fragment digest. It does not
  bind absolute position or surrounding context, so moving a marker between
  identical fragments with the same length/digest is not distinguishable by
  current-file validation.
- A current-file check cannot detect deletion of a complete marker + footnote
  pair; the remaining document is valid. Trusted historical Git snapshots are
  required to expose such deletion.
- Document bytes alone do not attribute actions to an actor; `actor` is a label.
  Git commit signatures sign snapshots, not individual review events.
- The core models `Revision` independent of file bytes; the service uses
  content tokens for the cross-process guard.
