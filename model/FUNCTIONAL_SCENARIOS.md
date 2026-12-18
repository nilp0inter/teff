# Teff functional scenario catalog

Black-box scenarios for the future editor, MCP server, and `teff check`
CLI. No implementation, storage schema, or library choice is implied.

Actors: **H** human editor user, **A** agent/automation via the same editor
or MCP operations, **X** external editor or ordinary filesystem change.

## Settled-behavior scenarios

### A01 — Add a comment thread
- Setup: Valid revision; selection covers a known body fragment with no existing discussion.
- Actions: H adds a comment at the selection (or A does the equivalent MCP action); save.
- Expected: One Teff discussion marker/footnote appears; public view shows the marker and human text; body B is unchanged; revision increments; commit/CI accept.
- Links: PUB-01, PUB-02, SEL-01, DOC-01, INT-01, CI-07.

### A02 — Reply to a thread
- Setup: Existing thread T with history and a valid document.
- Actions: A replies to T through MCP; H replies through the editor in another run.
- Expected: Reply is appended to T's history; T's root updates; other discussions' records, roots, and raw bytes stay unchanged; public view shows the new human text.
- Links: DOC-01, REV-02, INT-01, PUB-02.

### A03 — Resolve a thread
- Setup: Open thread T with at least one reply and valid metadata.
- Actions: H resolves T; save.
- Expected: T shows resolved; marker and full history remain; no history is deleted; commit and CI remain allowed.
- Links: REV-02, PUB-02, INT-01, CI-07.

### A04 — Unseen reply reopens
- Setup: T is resolved in a local revision.
- Actions: A records/adds a same-thread reply not seen by that resolution, then histories are combined.
- Expected: T is no longer resolved (reopened); original resolution and reply history remain visible; open review does not invalidate the file.
- Links: REV-02, CI-07.

### A05 — Other-thread reply preserves resolution
- Setup: T1 is resolved; T2 is another thread, including a case where both share the same occurrence.
- Actions: A replies on T2; H combines the histories.
- Expected: T1 stays resolved; T2 is independent; T1's marker, bytes, and root are unchanged.
- Links: REV-02, DOC-01.

### A06 — Create a suggestion
- Setup: Valid revision with an unchanged selection.
- Actions: H creates a pending suggestion for a target effect on that selection.
- Expected: Pending proposal appears; no body change yet; thread status and proposal decision are displayed separately; commit/CI accept.
- Links: REV-03, INT-01, CI-07.

### A07 — Revise a suggestion
- Setup: Pending suggestion P1 for version v1.
- Actions: A creates a revised suggestion P2 for v2 with a different target or effect.
- Expected: P1 and P2 are distinct proposal versions; P1's decision state is not inherited by P2; both pending alternatives are visible; commit/CI accept.
- Links: REV-01, REV-03, CI-07.

### A08 — Accept a suggestion
- Setup: Pending suggestion on an unchanged target at the expected revision.
- Actions: H accepts the suggestion; save.
- Expected: Decision is recorded for that exact version; incompatible pending alternatives at the same occurrence show superseded (not rejected); the effect is applied once; body changes only at the target; selection expectation and affected root update.
- Links: REV-03, REV-04, SEL-01, DOC-01, INT-01.

### A09 — Reject a suggestion
- Setup: Pending suggestion at the expected revision.
- Actions: H rejects it.
- Expected: Rejection decision is recorded for that exact version; no body effect is applied; history remains visible; commit/CI accept.
- Links: REV-03, INT-01, CI-07.

### A10 — Withdraw a suggestion
- Setup: Pending suggestion at the expected revision.
- Actions: A withdraws the proposal.
- Expected: Withdrawal decision is recorded; no effect is applied; no history is erased; commit/CI accept.
- Links: REV-04, INT-01, CI-07.

### A11 — Acceptance is confined to its exact version
- Setup: Actor accepts v1; before application/commit, a new revision changes the target to v2.
- Actions: A attempts to apply the v1 acceptance to v2 at a stale expected revision.
- Expected: v1 acceptance cannot authorize v2; stale revision is refused unchanged; applying to changed target is refused or requires a fresh decision; no silent carry-over.
- Links: REV-01, INT-02, INT-04, SEL-01.

### A12 — Overlapping discussions stay independent
- Setup: D1 and D2 are distinct discussions whose body selections overlap or share text; both valid.
- Actions: H replies or edits D1; save.
- Expected: D1's record/root updates; D2's record, marker, root, and raw bytes remain unchanged; both remain visible; commit/CI accept.
- Links: DOC-01, INT-01, PUB-02.

### A13 — Offline incompatible acceptances conflict
- Setup: Common starting revision with pending incompatible effects e1/e2 on one occurrence; two independent offline branches accept one each.
- Actions: A merges the two histories in both orders.
- Expected: Merge exposes an explicit conflict with both acceptances/contributors; neither arrival order selects a winner; no sole applicable effect is reported.
- Links: REV-04, REV-05.

### A14 — Identical effect accepted by two contributors
- Setup: Two branches independently accept the same target and same effect.
- Actions: H merges the branches, then merges the branch with itself.
- Expected: One effective change is represented/applied once; both contributors remain visible; no conflict is reported; repeated self-merge adds nothing.
- Links: REV-04, REV-05, DOC-01.

### A15 — External target edit causes desync
- Setup: Valid discussion with expected fragment/root and comments; metadata intact.
- Actions: X edits the selected Markdown fragment; H views/reads the discussion and attempts to apply a suggestion; save/commit; CI runs default and strict.
- Expected: Reading remains possible; metadata/expectation bytes are preserved; state is desynchronized (not corrupt); apply is refused; commit remains allowed; CI warns with exit 0 by default and exit 1 under strict.
- Links: INT-04, SEL-01, INT-02, PUB-02, CI-05.

### A16 — Metadata corruption and quarantine
- Setup: Document contains one corrupt discussion (bad root/marker) and one independent clean discussion; raw bytes are recorded.
- Actions: X/Agent attempts edit/apply/commit on the corrupt target; A edits the unrelated clean discussion; CI runs.
- Expected: Corrupt target changes and commit are refused; corrupt raw bytes are preserved; unrelated edit succeeds and leaves the corrupt record/root unchanged; no silent rehash; CI exits 1 in both modes.
- Links: INT-01, INT-03, INT-05, DOC-01, CI-05.

### A17 — Ambiguous boundaries are read-only
- Setup: Document has ambiguous Teff marker/footnote boundaries.
- Actions: H/A attempts edit or apply; H attempts commit; Agent runs CI in both modes.
- Expected: All writes and commit are refused with the document unchanged; raw bytes are untouched; CI exits 1 with ambiguity reported; inspection remains available.
- Links: INT-03, INT-05, CI-01, CI-05.

### A18 — Commit at the expected revision
- Setup: Valid document at revision R; another copy at R with corrupt metadata; a stale copy at R-1.
- Actions: H commits each; A checks that Git signing is external.
- Expected: Current valid revision commits and advances revision; stale revision and corrupt/ambiguous documents are refused unchanged; a valid Git signature does not make corrupt metadata valid.
- Links: INT-02, INT-03, REV-01.

### A19 — CI clean, open reviews, and no Teff data
- Setup: Separate files for clean discussion, open/unresolved review with pending suggestion, and ordinary Markdown with no Teff data.
- Actions: H runs CLI default and `--strict`; A repeats.
- Expected: Every file is checked; each exits 0 in both modes; open reviews remain valid; reports show pass with no writes.
- Links: CI-01, CI-02, CI-07.

### A20 — CI stale warning versus strict failure
- Setup: Valid file with an intact but desynchronized selection.
- Actions: Agent runs CI default, then `--strict`.
- Expected: Default exits 0 with a desync warning; strict exits 1; file bytes and metadata are unchanged.
- Links: CI-05, INT-04, SEL-01, CI-01.

### A21 — CI multi-file highest status and order
- Setup: Files include clean, stale, and invalid-metadata documents.
- Actions: H runs CI with the paths in several orders; A repeats with one invalid file.
- Expected: Every input is checked/reported; exit code is the maximum severity; stale alone gives 0 (warning) by default; any invalid file gives 1; exit/report observations are independent of file order.
- Links: CI-01, CI-02, CI-03, CI-04.

### A22 — CI rejects invalid Teff metadata
- Setup: Files for invalid metadata, Merkle mismatch, broken association, ambiguous boundaries, orphan marker, and duplicate marker.
- Actions: H runs CI default and strict; A runs with paths permuted.
- Expected: Each affected file is reported with file, location when known, affected discussion when identifiable, and reason; overall exit is 1 in both modes; no repair is attempted.
- Links: INT-03, CI-01, CI-02, CI-05.

### A23 — CI unreadable and no-input errors dominate
- Setup: Runs with no paths; one unreadable file; and a mixed run with an unreadable file plus an invalid metadata file in either order.
- Actions: Agent runs each invocation with default and strict.
- Expected: No paths exits 2; unreadable exits 2; any read error dominates invalid input and yields 2 regardless of order; readable inputs are still checked and reported where possible.
- Links: CI-06, CI-01, CI-02, CI-03, CI-04.

### A24 — CI is read-only and reports all inputs
- Setup: Snapshot raw bytes of valid, stale, corrupt, and invalid-association files.
- Actions: H/A runs default and strict checks.
- Expected: All files remain byte-identical; no metadata repair, hash update, signing, or commit occurs; every input appears in the report with reason and available location/discussion.
- Links: CI-01, CI-02, INT-04.

### A25 — Rendered UI and MCP have the same domain result
- Setup: Identical copies start at the same valid revision with the same actor and review action (comment, reply, accept, or apply), including stale-revision and corrupt-target comparisons.
- Actions: H performs the action through the rendered desktop UI; A invokes the corresponding MCP operation on an identical copy.
- Expected: Body B, public Markdown, semantic discussion and proposal state, conflicts, root presence and integrity, stable roots, refusals, and commit eligibility match.
- Exceptions: UUIDv7-generated IDs, event ordering, event-order-dependent summaries, dynamic root digests, and adapter error envelopes are normalized or asserted separately.
- Verification: Rendered-UI equivalence for comment, reply, accept/apply, and signed snapshot commits is automated by `crates/teff-scenarios/tests/a25_ui.rs` (real Tauri/WebKitGTK window through WebKitWebDriver; the `a25-ui` CI job runs it under Xvfb). The same real-UI suite covers corrupt-target refusal, the direct-edit anchor exception, and external-change reload with MCP stale-token refusal. The paired command-wrapper tests in `channels.rs` cover the paired stale-revision and corrupt-target refusal matrix.
- Exception: Desktop `direct_edit` uses `desktop_direct_edit`; MCP uses `direct_edit`. Their anchor behavior differs intentionally and is asserted in both the real-UI and command-wrapper tests.
- Links: `a25_ui.rs` real-UI scenarios (`a25_real_ui_paired_comment_reply_accept_apply_matches_mcp`, `a25_real_ui_corrupt_target_refusal_matches_mcp`, `a25_real_ui_direct_edit_anchor_matches_documented_exception`, `a25_real_ui_reloads_external_change_and_never_reuses_a_stale_token`); `channels.rs` A25 command-wrapper tests; INT-01, INT-02, DOC-01, PUB-02, REV-04, REV-05.

### A26 — Raw preservation and public Markdown view
- Setup: Document containing a Teff marker, summary, hidden metadata, ordinary Markdown, and ordinary footnotes.
- Actions: H opens raw and public views; X edits ordinary Markdown outside any Teff selection.
- Expected: Public view shows markers and human-readable footnote text but no machine metadata; body B removes Teff markers/footnotes/summaries, retains ordinary bytes/footnotes, and needs no rendered normalization; viewing changes no bytes; external ordinary edit does not rewrite any expectation.
- Links: PUB-01, PUB-02, SEL-01, INT-04, DOC-01.

### B08 — CI diagnostic locations and process details
- Setup: Valid Markdown, an aliased path, repeated invalid input, and a missing path.
- Actions: Run `teff check` in default and strict modes with the paths in forward and reverse order.
- Expected: Reports preserve argument order and display spelling, including aliases and repeats. Read errors dominate and produce exit 2; invalid input produces exit 1; clean input produces exit 0. Stdout contains the complete ordered report. Stderr is empty for these check reports. Locations are printed when the diagnostic defines a span.
- Links: `channels::generated_checks_are_read_only_and_preserve_input_order`, `crates/teff-cli/tests/cli.rs::b08_process_preserves_argument_order_alias_display_and_exit_codes`, CI-01, CI-02, CI-03, CI-05.

### A27 — Explicit recovery of a damaged document
- Setup: Document with an isolated corrupt discussion, current content token, trusted commit history, and non-empty actor and reason values.
- Actions: H/A runs explicit recovery through the service, the MCP tool `recover_document`, or desktop recovery controls with one selected mode.
- Expected: Recovery has no default mode. Each request requires the current content token and non-empty actor and reason. Restore validates historical bytes and overwrites the document. Remove requires unambiguous spans, preserves all other bytes, and produces a clean result. Accept appends a `recover` audit event and recomputes the root. The receipt records the selected mode, target, actor, reason, and remaining quarantine.
- Links: `channels::a27_recovery_receipt_preserves_quarantine_after_two_corruptions`; B07 implementation group; model/Recovery.lean, INT-01, INT-03, INT-05.

### A28 — Invalid recovery is refused without repair
- Setup: Corrupt or ambiguous document with missing actor or reason, missing mode, or stale content token, plus malformed metadata and an intact-root case.
- Actions: H/A submits each invalid recovery request through the service, MCP, or desktop controls.
- Expected: Recovery refuses missing mode, empty actor or reason, and stale or missing content token. Restore refuses invalid historical bytes. Remove and accept refuse ambiguous boundaries or malformed metadata. Accept refuses an intact root. Refusals preserve document bytes and quarantine state. Ordinary edits do not repair corrupt records.
- Links: `channels::a28_ambiguous_boundaries_refuse_recovery_without_repair`, `channels::a28_intact_root_accept_is_refused_without_repair`, `channels::a28_invalid_historical_restore_is_refused_by_all_channels`; B07 implementation group; model/Recovery.lean, INT-02, INT-03, INT-05.

## Policy-dependent and provenance-limited scenarios

These scenarios have no product-selected winner or automatic policy. The tests
assert the documented typed refusal or preservation behavior, not a chosen
outcome. External Git policy remains outside Teff.

### B01 — Opposed verdicts on one proposal
- Setup: Independent histories contain both acceptance and rejection/withdrawal for the same version, with no ordering rule chosen.
- Actions: H/A merges histories and inspects the proposal.
- Expected: Only the recorded histories/contributors are asserted; no winner, supersession, or automatic resolution is promised until policy is chosen.
- Links: `scenarios_integrity::b01_opposed_verdicts_are_refused_as_unsettled_policy`; REV-03, REV-05.

### B02 — Partial overlap application
- Setup: Two discussions/effects partially overlap the same target range, without an explicit overlap policy.
- Actions: H/A accepts or applies one effect and inspects the other discussion.
- Expected: Preservation of the other record/raw bytes and any resulting desync may be asserted, but which discussion owns the overlap or whether acceptance is allowed is not fixed.
- Links: `scenarios_integrity::b02_partial_overlap_application_has_typed_refusal`; DOC-01, INT-04.

### B03 — Publication cleanup versus concurrent reply
- Setup: One actor performs publication cleanup while an independent unseen reply is created concurrently.
- Actions: H/A combines cleanup and reply in either order.
- Expected: No outcome is fixed beyond preserving discoverable history; whether cleanup wins, aborts, or reopens is a policy decision.
- Links: `scenarios_integrity::b03_cleanup_versus_concurrent_reply_is_typed_refusal`; REV-02.

### B04 — Merge without common-base or independence evidence
- Setup: Branch histories are combined without trusted evidence of a common base or independent changes.
- Actions: H/A merges and requests conflict/supersession observations.
- Expected: Conflict, supersession, and identical-effect conclusions are withheld unless the caller supplies the required provenance assumptions.
- Links: `scenarios_integrity::b04_merge_without_provenance_is_typed_refusal`; REV-05.

### B05 — Git signatures, history, and whole-pair deletion
- Setup: A signed commit exists; or an entire Teff marker+footnote pair was removed compared with a trusted earlier snapshot.
- Actions: H/A inspects current files, signature, and history.
- Expected: Teff current-file checks cannot prove historical absence or intent; a valid signature does not establish review authorship or metadata validity; Git verification remains external.
- Links: `scenarios_integrity::b05_signatures_and_whole_pair_deletion_do_not_prove_teff_validity`, `history_oracle::history_oracle_records_whole_pair_deletion`, `history_oracle::history_oracle_records_identical_fragment_marker_movement`, `history_oracle::history_oracle_distinguishes_unsigned_root_recomputation_from_authenticity`; REV-01, INT-03.

### B06 — Main-only Teff workflows under remote policy
- Setup: Local commits/conflicts exist, a non-`main` branch is active, and remote authorization/branch protection varies.
- Actions: H/A invokes Teff commit/push/merge from a non-`main` branch and from `main`; also attempts remote operations under differing trust/protection policies.
- Expected: Teff's own commit/push/merge operations target `main` and refuse or clearly prevent other-branch workflows. Remote authorization, branch protection, credentials, hooks, and signature trust remain external.
- Links: `scenarios_integrity::b06_main_only_workflows_refuse_feature_branch`; INT-02, REV-05. Remote policy stays external.

## Implementation groups

### B07 — Recovery mechanisms
- Scope: Group the service, MCP, and desktop recovery tests for A27 and A28.
- Links: `scenarios_integrity::b07_*`; `channels::a27_*`; `channels::a28_*`.

### B09 — Explicit recovery policy
- Scope: Group tests that ordinary operations remain refused until explicit recovery and a guarded commit.
- Links: `scenarios_integrity::b09_ordinary_operations_refused_until_explicit_recovery_commits`; A27 and A28.
