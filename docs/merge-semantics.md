# Review and merge semantics

Teff has two related semantic layers:

1. The **core review algebra** (`teff-core::review`) over immutable submitted
   events, exact proposal versions, decisions, resolutions, supersession, and
   conflicts.
2. The **document semantic three-way merge** (`teff-merge`) over parsed Teff
   documents (body bytes with markers plus discussion definitions), used by
   `teff-service` to reconcile two Git branches.

The layers are connected by `teff-service::document::map_history`, which decodes
format event XML into `SubmittedEvent`s. The document merge unions event XML
elements and recomputes roots; the resulting document's decoded history is what
reports proposal verdicts and accepted-effect conflicts.

## Core review algebra

### Immutable events and exact versions

A `ProposalVersion` binds `id`, `thread`, `revision`, `occurrence`, `anchor`, and
`effect` (replacement bytes). `ProposalDraft` is mutable only before
`submit(event_id, version_id)` creates an immutable `SubmittedEvent`. Events are
stored in `History` keyed by `EventId`; inserting an identical event is
idempotent, while different content at the same id fails with
`HistoryError::EventIdCollision`.

Decisions are recorded against the complete `ProposalVersion` value. Only
decisions whose version equals the queried version count:
`proposal_verdict` returns `Pending`, `Decided(kind)`, or `Opposed(set of
kinds)`. A decision on one version never transfers to another revision or a
version with a changed anchor/effect/occurrence/thread/id. The service's
`prepare_decide` resolves `version_id` from existing proposal events and stores
`actor`, `target_version`, `decision`, and optional `seen_versions`; a later
edit/reattach does not alter stored proposal fields.

### Resolution and reopening

A `Resolution` records the reply event ids observed at resolution time for its
thread. `thread_status(thread)` collects all current reply events for that
thread and examines resolutions for the same thread:

- `Resolved` if at least one resolution's `seen_replies` contains every current
  reply id;
- `Reopened` if a resolution exists but none covers all current replies;
- `Open` if there is no resolution.

Therefore an unseen same-thread reply reopens a resolved thread, while a reply
on another thread does not, even when both discussions share the same
occurrence. Resolve does not delete the marker or history. In the service,
`prepare_resolve` records the current reply ids in `seen`, while `prepare_reopen`
is implemented as a new `reply` event; resolving again with the new reply id in
`seen` restores `Resolved`. No automatic publication cleanup exists:
`State::publication_cleanup` returns `UnsettledPolicy::CleanupVersusReply`.

### Supersession

`is_superseded(version)` is derived, not stored:

- the version was proposed (`proposed_versions()` contains it);
- it has no exact-version decision (`!is_decided`);
- some accept decision exists on a version with the same occurrence and a
  different effect, and that accept's `seen_versions` contains the version
  (`accepts_after`).

Supersession does not create a rejection event, so `is_rejected(version)` stays
false. An explicit reject/withdraw/accept decision on the version makes it
decided and therefore not superseded. `Review.superseded_not_rejected` proves
that a superseded version has no rejection for that version under the model.

### Accepted effects, contributors, and conflicts

For an occurrence, `accepted_effects` is the set of effects from all accept
decisions whose version occurrence matches. `accepted_contributors(occurrence,
effect)` is the actor set, `has_accepted` checks existence, and
`conflict(occurrence)` returns `Conflict { occurrence, effects, contributors }`
when at least two distinct effects are accepted. `sole_applicable_effect`
returns an effect only when exactly one distinct effect is accepted.

Consequences:

- Identical target/effect accepted by multiple actors counts as one effect and
  retains the union of contributors.
- Incompatible acceptances for the same occurrence produce an explicit conflict
  with no winner; arrival order and commit time do not choose one.
- `State::apply_accepted_effect` refuses a conflict with `RefusalReason::Conflict`,
  refuses no accepted effect with `NoAcceptedEffect`, and refuses opposed
  verdicts in the occurrence with `UnsettledPolicy::OpposedVerdicts`.
- Applying a sole accepted effect is guarded by the exact anchor digest. If the
  current selected fragment already equals the effect bytes at the same length,
  application is a no-op (returns the state unchanged). Otherwise
  `guarded_splice` replaces the selected bytes, updates the target anchor/root,
  and shifts later marker endpoints.
- Partial/nested overlap with another discussion's selected range is refused
  before splicing with `UnsettledPolicy::PartialOverlapApplication`; all records
  remain present.

### History merge and common base

`History::union` is a semilattice operation (idempotent, commutative,
associative on non-colliding event ids), retaining event payloads unchanged and
iterating in id order. `merge_from_common_base(base, left, right)`:

1. checks every event in `base.history` is present identically in both `left`
   and `right`; missing → `MergeError::CommonBaseMissing`, differing →
   `MergeError::CommonBaseMismatch`;
2. unions `left` and `right`; conflicting event id content →
   `MergeError::EventIdCollision`;
3. returns `MergeResult { base_revision: base.revision, history }`.

The caller supplies the common base; the implementation checks event inclusion
in both branches but does **not** prove branch independence or that histories
are otherwise causally related. `merge_without_common_base` always refuses with
`UnsettledPolicy::MissingCommonBaseProvenance`, withholding conflict and
supersession claims.

## Document three-way merge (`teff-merge`)

### Inputs and splitting

`merge_with(base, ours, theirs, summarize)` parses all three byte documents with
`teff_format::Document::parse`. Any document where `is_valid()` is false
(malformed, ambiguous, corrupt root, diagnostics/quarantine) fails with
`MergeError::Input` identifying `Side::{Base, Ours, Theirs}` and diagnostics.
A valid but desynchronized document is still accepted because format validity
ignores stale targets.

Each valid document is split by `split_document`:

- `body_with_markers`: raw bytes before the first discussion definition start
  (or all raw bytes when there are no discussions). Markers and ordinary body
  bytes are retained.
- `definitions`: map from discussion id to `Discussion` (from
  `ParsedDiscussion::to_discussion`, retaining stored root).

### Body merge

`merge_bodies` uses `diffy::MergeOptions` with `ConflictStyle::Diff3`,
`IncompleteHunkStyle::Git`, and a conflict marker length computed from the
longest consecutive run of the same `<`, `|`, `=`, or `>` character in the
inputs plus one, minimum 7, so conflict markers cannot collide with existing
lines. `merge_bytes` returns either clean bytes or marked bytes.
`parse_body_conflicts` parses the marked bytes into ordered
`BodyPart::Context`/`BodyPart::Conflict(BodyConflict { base, ours, theirs })`
parts. The merge is line-oriented; it does not reinterpret Markdown or Teff
anchors beyond the marker tokens carried in the body.

### Discussion definition merge

For each discussion id present in any side:

1. **Trivial states.** `same_state` compares semantic state (id, anchor identity
   = occurrence + byte length + expected SHA-1, summary, and ordered events);
   marker endpoint and root are not part of semantic equality. If ours ==
   theirs, keep ours. If ours == base, keep theirs. If theirs == base, keep ours.
   This includes `None` (deletion) so one-sided additions/deletions/edits apply
   directly.
2. **Delete versus modify.** If one side is absent and the other differs from
   base (with base present):
   - if the modified side is a pure reply extension of base (same anchor
     identity, event map is a strict superset with all base events unchanged),
     emit `DiscussionConflictKind::CleanupVsReply` (compared without requiring
     summary equality);
   - otherwise emit `DeleteVsModify`.
   No merged discussion is produced for that id.
3. **Both present.** `merge_both_present`:
   - **Anchor identity** is merged field-wise (`merge_field`): equal sides win;
     one side equal to base adopts the other; otherwise emit
     `AnchorOccurrence { base, ours, theirs }` conflict.
   - **Events** are unioned by event id (`union_events`). Same id and identical
     element → one. Same id with different attributes/content → emit
     `EventIdCollision { event_id, ours, theirs }` conflict. Events only on one
     side are included.
   - **Summary** conflicts only when anchor identities and event maps are
     identical but summaries differ (`Summary { base, ours, theirs }`). When
     both sides changed events/summary compatibly, `summarize(discussion_id,
     occurrence, anchor, merged_events)` computes the new visible summary. A
     summary renderer error propagates as `MergeError::SummaryRenderer`.
   - If identity, event collisions, or summary conflict prevent merging, no
     merged discussion is returned for that id.
   - Otherwise a new `Discussion::new(...)` is constructed with the merged
     identity, summary, merged events (sorted by id), and base/ours marker
     endpoint (not semantically relevant); `Discussion::new` recomputes the
     canonical Merkle root.
4. **Cross-discussion event ids.** `check_cross_discussion_events` detects an
   event id appearing in more than one merged discussion and reports
   `EventIdAcrossDiscussions { event_id, first_discussion, second_discussion }`.

The merge outcome is either `MergeOutcome::Clean(bytes)` or
`MergeOutcome::Conflicts(ConflictReport { body, definitions })`. On conflicts no
merged bytes are produced. If body and definitions merge cleanly, `encode` is
called; marker-association codec failures (`MarkerWithoutDiscussion`,
`DiscussionWithoutMarker`, `DuplicateMarker`) are converted into a
`MarkerAssociation` discussion conflict in the report, while other codec errors
propagate as `MergeError::Codec`.

### Summary behavior across branches

- One-sided changes do not call the summary renderer; they preserve the stored
  summary from the modified side.
- Compatible two-sided event changes call the supplied summarizer. The service
  passes `render_summary_for_merge`, which delegates to `summary_for_events`:
  it formats the event with the greatest UUIDv7 id (not a causal ordering),
  sanitizes to a single line, and truncates to 100 characters plus `...`.
- Identical events with differing summaries are an explicit `Summary` conflict,
  resolved only by choosing a side/base.

## Explicit conflict resolution (`resolve_with`)

`ConflictPlan` maps:
- body hunk indices to `BodyChoice::{Base, Ours, Theirs, Delete}`;
- discussion ids to `DiscussionChoice::{Base, Ours, Theirs, Delete}`.

`resolve_with(base, ours, theirs, plan, summarize)` first runs merge analysis
and requires:

- a body choice for every reported body hunk and no extra indices;
- a discussion choice for every conflicting discussion id and no extras;
- `Base` choice is refused with `UnavailableChoice` when the discussion was
  absent in base.

Resolution behavior:

- **Body hunks.** Context bytes are copied; each hunk uses the chosen side's
  bytes or empty bytes for `Delete`.
- **Discussion delete.** `Delete` removes the definition and all occurrences of
  its marker token from the body (subject to marker reconciliation).
- **Delete-vs-modify / cleanup-vs-reply.** Choosing a present side selects that
  side's discussion (and its existing marker association); choosing the deleted
  side yields no definition. Choosing `Base` returns base if present.
- **No summary/anchor/event conflict.** Uses the merged discussion if available,
  otherwise the chosen side.
- **Summary/anchor/event conflicts.** If one side is absent, selects the
  available side. When both exist, choosing `Ours`/`Theirs`:
  - anchor identity comes from the chosen side for `AnchorOccurrence`, else
    merged field selection with chosen-side fallback;
  - events are unioned by id, using the chosen side's element for colliding
    event ids and retaining all non-colliding events from both sides;
  - summary comes from the chosen side for `Summary` conflict, otherwise is
    re-rendered with the supplied summarizer from the merged events;
  - the discussion is rebuilt with `Discussion::new`, recomputing its root.
- **Marker reconciliation.** The resolver computes marker occurrences in the
  merged body by scanning exact marker tokens for all known discussion ids. A
  resulting definition requires exactly one marker; zero markers or duplicate
  markers with no unique chosen-side preferred endpoint fail with
  `ResolveError::MarkerAssociation`. A deleted discussion has all its marker
  tokens removed. Duplicate markers are reduced to the one matching the chosen
  side's preferred endpoint when unambiguous.
- Finally all discussions are rebuilt, sorted, and encoded canonically; marker
  association codec failures become `ResolveError::MarkerAssociation`.

Missing/extra plan choices are rejected with `MissingBodyChoice`,
`ExtraBodyChoice`, `MissingDiscussionChoice`, `ExtraDiscussionChoice`,
`UnavailableChoice`, or `MarkerAssociation`.

## Service-level semantic merge and Git workflow

`teff-service::semantic_merge` and `resolve_semantic_conflicts` enforce Git and
document guards:

- repository must be on branch `main`; worktree must be clean; `expected_head`
  must equal current `HEAD`;
- requested documents must be non-empty, unique normalized repository-relative
  paths; all are locked with `DocumentLock`;
- each document's current on-disk bytes must match the request `content_token`;
- `git.fetch(remote)` fetches `+refs/heads/main:refs/remotes/<remote>/main`
  (no tags/prune/submodules); merge base is
  `git merge_base(expected_head, fetched.commit)`.

For `semantic_merge`, each requested document is read from base
(`merge_base`), ours (`expected_head`), and theirs (fetched commit), verified
again against the requested token for ours, and passed to `merge_with` with
`render_summary_for_merge`. If any document has conflicts, the service returns
`SemanticMergeView { status: "conflicts", conflict_report }` **without writing
the worktree or committing** (the fetch has updated the remote-tracking ref).
If all documents are clean, the service completes the merge:

1. `Git::begin_merge_fetched_main(remote)` fetches again and starts
   `git merge --no-commit --no-ff --no-edit --no-autostash -- <tracking ref>`;
   it reports `Prepared`/`Conflicts` with claimed ours/theirs/base, or
   `UpToDate`/`FastForward`.
2. For prepared merges, it rechecks that ours == `expected_head`, theirs == the
   fetched commit, and base is unchanged; otherwise it aborts the merge and
   returns a stale/merge error.
3. It writes each merged document atomically, stages the requested paths, checks
   that no unmerged Git conflicts remain, verifies `MERGE_HEAD == theirs`, and
   commits with `git commit --no-edit -S` (a signed merge commit). Any failure
   after starting the merge triggers `git merge --abort` when a merge is in
   progress.
4. Returns `SemanticMergeView` with status `clean` (or `up_to_date`/
   `fast_forward`), base/ours/theirs commit ids, merge commit and parents when
   created, per-document merged bytes, and no conflict report.

For `resolve_semantic_conflicts`, the request must include `expected_head`,
`expected_theirs` (the reported conflict `theirs`), remote, documents, and a
`plans` map keyed by document path. Every requested document path needs a plan
and no extra keys are accepted; each plan's body/discussion choices must cover
exactly the reported conflicts (validated by `resolve_with`). The service
fetches and requires `fetched.commit == expected_theirs`, computes merge base,
resolves every document with `resolve_with`, validates merged bytes with
`Document::parse(...).is_valid()`, then completes the merge through the same
prepared-merge, atomic write/stage/signed-commit/abort path. Conflict-plan
errors use `InvalidConflictPlan`; marker association failures use
`SemanticResolution`; input/codec failures use `SemanticMerge`.

### Incompatible acceptance merge behavior

`teff-merge` unions decision event elements like any other events; it does not
refuse a clean merge merely because two branches accepted different proposal
versions at one occurrence. After the semantic merge commits, the resulting
document contains both accept decision events and the core history derives an
explicit `Conflict`/`ConflictView` with both effects and contributors. No
winner is selected, and `apply_accepted` refuses with `RefusalReason::Conflict`.
Scenario A13 verifies both merge orders preserve the same conflict and
contributors. Identical acceptance by two contributors produces one accepted
effect with the contributor union, and a later self-merge is `up_to_date`
(A14). Opposed accept/reject verdicts on one proposal make its verdict
`Opposed`; applying the occurrence is refused with
`UnsettledPolicy::OpposedVerdicts`.

## Unsettled policies and limits

- **Cleanup versus concurrent reply.** No publication cleanup is implemented.
  Core `publication_cleanup()` refuses with `CleanupVersusReply`. Document merge
  classifies a one-side deletion versus a pure reply extension as a
  `CleanupVsReply` conflict requiring an explicit resolution choice; it does
  not decide whether cleanup wins, aborts, or reopens.
- **Opposed verdicts.** Core history exposes `ProposalVerdict::Opposed` and
  applies no winner; `apply_accepted_effect` returns a typed refusal. No
  resolution rule is selected.
- **Partial overlaps.** No overlap-ownership policy exists. Application across
  partially overlapping or nested selections is refused with
  `PartialOverlapApplication`; both discussions are preserved. Merge body
  conflicts and marker associations remain explicit conflict reports.
- **Common-base and independence provenance.** `merge_from_common_base` checks
  event inclusion only; independence and causal provenance are caller-supplied
  assumptions not verified. `merge_without_common_base` withholds conflict/
  supersession claims with `MissingCommonBaseProvenance`.
- **Git identity and trust.** `teff-git` and the service delegate signing and
  signature verification to system Git. Valid signatures bind commits, not
  individual Teff events; key trust, branch protection, and remote authorization
  are external. All Teff Git writes target `main`; remote policy is not modeled.
- **Merge layer scope.** Document merge does not run the full review policy
  engine. It merges bodies and definition fields/events, recomputes roots, and
  reports structural conflicts; supersession/conflict/opposed verdicts are
  derived when the merged document is decoded into core history. Unrecognized
  event kinds are preserved in XML/leaves and ignored by that decoding.
- **Stale/desynced inputs.** Valid documents with stale selections are accepted
  as merge inputs; merge does not require synchronization, and merged output is
  canonical-valid even if a target becomes desynchronized after body edits.
- **No automatic conflict winner.** All body and definition conflicts require
  explicit plan choices. Plan resolution is atomic at the service level for
  completion failures (the Git merge is aborted), but a fetch updates the
  remote-tracking ref before any conflict report.
