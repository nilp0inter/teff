# Teff model invariants

- **PUB-01.** Support: `Selection.B_marker_insert`. Preconditions: any prefix, suffix, and inserted marker.
  Consequence: body `B` is unchanged. Not guaranteed: footnote removal, summary edits, arbitrary actions, UI/MCP equivalence.
- **SEL-01.** Support: `Selection.selectLast_of_guard`, `Selection.selectLast_zero`, `Selection.selectPrefix_target`, `Selection.replaceLast_match`, `Selection.replaceLast_stale`, `Selection.replaceLast_none`.
  Preconditions: guard true for nonzero selection, zero accepted, matching digest for replacement, stale mismatch, absent selection. Consequence: exact last-n suffix, `some []` for zero, exact target after any prefix, replacement only on match, otherwise none. Not guaranteed: real UTF-8 boundary validation, marker capture, parsing, serialization, collision resistance.
- **PUB-02.** Support: `Selection.publicView_mapMeta`. Preconditions: arbitrary metadata map and document.
  Consequence: hidden-metadata edits leave public view unchanged; markers and summaries remain. Not guaranteed: renderer correctness, serialized metadata hiding, public summary/body edits.
- **DOC-01.** Support: `TeffModel.mutate_preserves_unrelated`, `TeffModel.replace_all_intact`, `Merkle.root_plug`. Preconditions: different record id, intact replacement and list, arbitrary hash/context/tree.
  Consequence: unrelated records survive mutation, intact lists stay intact, context-path recomputation equals rooting the plugged tree. Not guaranteed: global collision-free root equality, serialization, arbitrary tree equality, collision resistance.
- **REV-01.** Support: `Review.decisions_stay_on_their_version`. Preconditions: `OnlyDecisionsFor h u`, `u ≠ v`, arbitrary actor/decision.
  Consequence: no decision for `v` in `h`. Not guaranteed: multiple-version histories absent the precondition, authorization, chronology, non-repudiation.
- **REV-02.** Support: `Review.unseen_reply_reopens`, `Review.other_thread_reply_preserves_resolved`. Preconditions: same thread and unseen reply for reopening; different thread and resolved history for preservation.
  Consequence: unseen same-thread reply makes merged history unresolved; other-thread reply preserves resolution despite shared occurrence. Not guaranteed: real concurrency/causal order, cleanup, marker retention, full state machine.
- **REV-03.** Support: `Review.accepted_supersedes_pending`, `Review.superseded_not_rejected`, `Review.accept_v60_supersedes_pending_v45`. Preconditions: proposed undecided `v`, accepting event of `u` with `v` in `seen`, same occurrence, different effect.
  Consequence: `v` is `Superseded`, no rejection decision exists, concrete witness reachable. Not guaranteed: seen-list truth, cross-branch rejection absence, global ordering, resolution policy.
- **REV-04.** Support: `Review.merged_contributors`, `Review.accepted_merge_iff`, `Review.hasAccepted_merge_iff`, `Review.exists_merge_iff`, `Review.merge_comm`, `Review.merge_idem`, `Review.merge_assoc`. Preconditions: arbitrary histories, occurrence, effect; arbitrary event type for merge laws.
  Consequence: merged contributors are the union, acceptance/existence split as disjunctions, merge is commutative, idempotent, associative. Not guaranteed: actor authentication, counting or identity dedup, signatures, causal order, event multiplicity.
- **REV-05.** Support: `Review.incompatible_acceptances_conflict`, `Review.conflicted_no_sole_applicable`, `Review.compatible_sole_applicable_merge`, `Review.reachable_conflict`. Preconditions: incompatible accepts at one occurrence, conflict premise for no sole effect, sole applicable effect in both histories for compatibility.
  Consequence: merged history conflicts, conflicted history has no `SoleApplicable` effect, compatible sole effect remains sole, witness reachable. Not guaranteed: independence/common-base provenance (caller-supplied, unmodeled), concurrency, automatic winner, resolution policy.
- **INT-01.** Support: `TeffModel.corrupt_target_refused`, `TeffModel.apply_refuses_unsynced`, `TeffModel.root_mismatch_refused`, `TeffModel.mutate_preserves_unrelated`, `TeffModel.mutate_succeeds`, `TeffModel.edit_succeeds`, `TeffModel.mutate_preserves_valid`. Preconditions: current revision and well-formed document, listed bad-target conditions, intact next and passing gate for success, unrelated id for preservation.
  Consequence: listed refusals return original state, unrelated records survive, successful edit/apply increments revision and replaces only matching id, validity preserved. Not guaranteed: total theorem for all refusal branches, rollback/audit, recovery policy, actor/channel gates.
- **INT-02.** Support: `TeffModel.mutate_stale_unchanged`, `TeffModel.commit_some_iff`. Preconditions: stale revision for mutation; arbitrary state for commit equivalence.
  Consequence: stale mutation is unchanged; commit is non-`none` iff revision matches and document is valid. Not guaranteed: content-based staleness, retry behavior, conflict detection, merge semantics.
- **INT-03.** Support: `TeffModel.commit_refuses_corrupt`, `TeffModel.ambiguous_read_only`, `TeffModel.structure_failure_refused`, `TeffModel.root_mismatch_refused`. Preconditions: corrupt member, ambiguous document, structural flag false, or root mismatch.
  Consequence: commit is `none`, ambiguous documents refuse edit/apply and fail CI in both modes, structural failure fails both CI modes, root mismatch refuses edit/apply. Not guaranteed: concrete parser diagnosis, isolation boundaries, repair, recovery, raw-byte handling.
- **INT-04.** Support: `TeffModel.intact_ignores_actual`, `TeffModel.commit_some_iff`, `TeffModel.apply_refuses_unsynced`, `TeffModel.stale_only_warns`, `TeffModel.health_bad_iff`. Preconditions: matching target id, intact but unsynced target for apply refusal; current valid revision for commit; valid stale document for warning.
  Consequence: `actual` changes do not affect `intact`, commit does not require sync, apply refuses unsynced target, CI warns by default and fails strict, bad health iff not intact. Not guaranteed: external comparison mechanics, auto-repair, absence of untracked edits.
- **INT-05.** Support: `TeffModel.mutate_preserves_unrelated`, `TeffModel.edit_succeeds_beside_corrupt`, `TeffModel.commit_refuses_corrupt`, `TeffModel.ambiguous_read_only`. Preconditions: different id for unrelated preservation, clean update gates, corrupt record present, ambiguous document.
  Consequence: unrelated records survive, witness edits beside bad-root record while preserving it, corrupt document cannot commit, ambiguous document is read-only. Not guaranteed: explicit quarantine state, recovery, raw serialized byte proof, partial-overlap policy.
- **CI-01.** Support: definitions `TeffModel.fileStatus`, `TeffModel.itemStatus`, `TeffModel.ci` (no state or I/O parameter); no dedicated purity theorem.
  Preconditions: arbitrary model, strict flag, input list. Consequence: CI status is a pure function and cannot write, repair, update hashes, sign, or commit in the model. Not guaranteed: actual CLI/file-system behavior, repair reporting, output formatting.
- **CI-02.** Support: structural `TeffModel.itemStatus` per input and `TeffModel.ci` map/fold via `TeffModel.aggregate_cons`; no named independence theorem.
  Preconditions: arbitrary input list. Consequence: each file status depends only on its document and strict flag; combination uses status max only. Not guaranteed: inter-file filesystem effects, path aliasing, diagnostic order.
- **CI-03.** Support: `TeffModel.ci_perm`, `TeffModel.aggregate_perm`, `TeffModel.perm_isEmpty`. Preconditions: input list permutation.
  Consequence: CI status and emptiness are invariant under permutation. Not guaranteed: report order, diagnostic order, constraints beyond multiset permutation.
- **CI-04.** Support: `TeffModel.Status.rank_max`, `TeffModel.aggregate_cons`, `TeffModel.aggregate_top`, `TeffModel.max_mono`, `TeffModel.max_unreadable_left`, `TeffModel.max_unreadable_right`. Preconditions: arbitrary statuses; unreadable member for top dominance.
  Consequence: max rank equals maximum rank, aggregation is fold-max, unreadable dominates, rank comparison is monotone. Not guaranteed: process exit codes, CLI formatting, ordering among equal statuses.
- **CI-05.** Support: `TeffModel.itemStatus_strict_mono`, `TeffModel.ci_strict_mono`, `TeffModel.stale_only_warns`, `TeffModel.fileStatus_false_iff`, `TeffModel.fileStatus_true_iff`. Preconditions: arbitrary item/list; valid stale document for warning.
  Consequence: strict rank never decreases, valid stale input is ok by default and invalid under strict, exact ok conditions hold. Not guaranteed: diagnostic text or policy failures outside the status model.
- **CI-06.** Support: `TeffModel.ci_empty`, `TeffModel.ci_unreadable_forces_top`. Preconditions: empty input list; unreadable item present.
  Consequence: empty input and any unreadable item yield unreadable, the highest status. Not guaranteed: CLI invocation parsing, missing-path vs read-error distinction, diagnostic contents.
- **CI-07.** Support: `TeffModel.clean_examples_pass`, `TeffModel.clean_passes`, `TeffModel.fileStatus_false_iff`, `TeffModel.fileStatus_true_iff`. Preconditions: clean intact synchronized records with structural flag true, empty parsed document, valid nonstale document.
  Consequence: empty document and clean unresolved record pass both modes; unresolved flag does not affect validity or CI. Not guaranteed: thread/proposal lifecycle or all open-review workflows.

## Not verified / parameters

- **Independence and common-base provenance:** unmodeled; Review header and `incompatible_acceptances_conflict` comment require caller-supplied assumptions.
- **Partial overlaps:** no overlap relation or ordering model; policy remains unsettled.
- **Opposed verdicts:** no resolution rule; only exact-version decision histories are modeled.
- **Cleanup vs reply:** no publication cleanup, retention, or concurrent timing model; resolution is only a seen predicate.
- **Parser/renderer correctness:** `Elem`, `bytesDoc`, `Doc`, `Bytes`, `Digest`, and `Model.rootOf` are abstract; Markdown, UTF-8, parsing, rendering, serialization, and viewers are not verified.
- **Hash collision resistance:** no cryptographic proof; `Merkle.collision_of_same_root` only derives an occurring-input collision from equal roots of distinct trees.
- **Complete marker and footnote deletion:** no detection theorem; current-file checks cannot prove historical absence and snapshot comparison is unmodeled.
- **Git signature and history:** no signing, commits, authors, trust policy, or historical verification appears in the models.
- **Structural marker validation is abstract:** `structureOK`, `wellFormed`, and `markerOK` are opaque flags; orphan, duplicate, and ambiguous associations are not proved beyond those flags.
