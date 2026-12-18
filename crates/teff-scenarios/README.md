# Teff functional scenario suite

Black-box executable coverage for `model/FUNCTIONAL_SCENARIOS.md`, driven
through the final service, format, core, Git, merge, MCP, and desktop command
APIs with temporary documents and signed temporary Git repos.

Run with:

```sh
direnv exec . cargo test -p teff-scenarios
```

Paired channel tests use command wrappers unless noted; `tests/a25_ui.rs`
drives the real Tauri/WebKitGTK desktop window through WebKitWebDriver.
Policy-dependent scenarios assert the documented typed refusal.

## Coverage map

| Catalog ID | Scenario | Test or external owner |
|---|---|---|
| A01 | Add a comment thread | `scenarios_edit::a01_add_comment_thread_preserves_body_and_accepts_checks` |
| A02 | Reply to a thread | `scenarios_edit::a02_reply_updates_only_thread_root_and_public_text` |
| A03 | Resolve a thread | `scenarios_edit::a03_resolve_thread_keeps_history_and_accepts_commit_and_checks` |
| A04 | Unseen reply reopens | `scenarios_edit::a04_unseen_same_thread_reply_reopens_after_resolution` |
| A05 | Other-thread reply preserves resolution | `scenarios_edit::a05_other_thread_reply_preserves_resolved_shared_occurrence` |
| A06 | Create a suggestion | `scenarios_edit::a06_create_pending_suggestion_without_body_change` |
| A07 | Revise a suggestion | `scenarios_edit::a07_revised_suggestion_does_not_inherit_decision_state` |
| A08 | Accept a suggestion | `scenarios_edit::a08_accept_supersedes_alternatives_and_applies_once` |
| A09 | Reject a suggestion | `scenarios_edit::a09_reject_records_decision_without_body_effect` |
| A10 | Withdraw a suggestion | `scenarios_edit::a10_withdraw_records_decision_without_erasing_history` |
| A11 | Acceptance confined to exact version | `scenarios_edit::a11_acceptance_is_confined_to_its_exact_version` |
| A12 | Overlapping discussions independent | `scenarios_edit::a12_overlapping_discussions_remain_independent` |
| A13 | Offline incompatible acceptances conflict | `scenarios_merge::a13_offline_incompatible_acceptances_conflict_in_both_merge_orders`, `scenarios_merge::a13_explicit_semantic_merge_conflict_resolution` |
| A14 | Identical effect accepted by two contributors | `scenarios_merge::a14_identical_acceptance_unites_contributors_once_and_self_merge_is_noop` |
| A15 | External target edit causes desync | `scenarios_integrity::a15_external_target_edit_desyncs_without_corrupting_metadata` |
| A16 | Metadata corruption and quarantine | `scenarios_integrity::a16_corrupt_discussion_is_quarantined_while_unrelated_edits_succeed` |
| A17 | Ambiguous boundaries read-only | `scenarios_integrity::a17_ambiguous_boundaries_are_read_only_and_fail_checks` |
| A18 | Commit at expected revision | `scenarios_integrity::a18_commit_at_expected_revision_and_signed_verification` |
| A19 | CI clean, open, pending, plain | `scenarios_ci::a19_ci_accepts_clean_open_pending_and_plain_markdown` |
| A20 | CI stale warning versus strict failure | `scenarios_ci::a20_ci_stale_target_warns_by_default_and_fails_strict` |
| A21 | CI multi-file highest status and order | `scenarios_ci::a21_ci_multi_file_highest_status_is_order_independent` |
| A22 | CI rejects invalid Teff metadata | `scenarios_ci::a22_ci_rejects_all_invalid_metadata_categories` |
| A23 | CI unreadable/no-input dominance | `scenarios_ci::a23_ci_unreadable_and_no_input_errors_dominate` |
| A24 | CI read-only reports every input | `scenarios_ci::a24_ci_is_read_only_and_reports_every_input` |
| A25 | Rendered UI and MCP same domain result | `a25_ui::a25_real_ui_paired_comment_reply_accept_apply_matches_mcp`, `a25_ui::a25_real_ui_corrupt_target_refusal_matches_mcp`, `a25_ui::a25_real_ui_direct_edit_anchor_matches_documented_exception`, `a25_ui::a25_real_ui_reloads_external_change_and_never_reuses_a_stale_token` (real Tauri/WebKitGTK UI via WebKitWebDriver, run in the `a25-ui` CI job); `channels::a25_paired_comment_reply_accept_and_apply_match_domain_state`, `channels::a25_paired_stale_revision_and_corrupt_target_refusals_match`, `channels::a25_direct_edit_channels_keep_their_documented_anchor_difference` |
| A26 | Raw preservation and public Markdown | `scenarios_edit::a26_raw_preservation_and_public_markdown_view` |
| A27 | Explicit recovery of a damaged document | `channels::a27_recovery_receipt_preserves_quarantine_after_two_corruptions`; implementation group `scenarios_integrity::b07_*` |
| A28 | Invalid recovery is refused without repair | `channels::a28_ambiguous_boundaries_refuse_recovery_without_repair`, `channels::a28_intact_root_accept_is_refused_without_repair`, `channels::a28_invalid_historical_restore_is_refused_by_all_channels`; implementation group `scenarios_integrity::b07_*` |
| B01 | Opposed verdicts on one proposal | `scenarios_integrity::b01_opposed_verdicts_are_refused_as_unsettled_policy` |
| B02 | Partial overlap application | `scenarios_integrity::b02_partial_overlap_application_has_typed_refusal` |
| B03 | Publication cleanup versus reply | `scenarios_integrity::b03_cleanup_versus_concurrent_reply_is_typed_refusal` |
| B04 | Merge without common-base provenance | `scenarios_integrity::b04_merge_without_provenance_is_typed_refusal` |
| B05 | Git signatures, history, whole-pair deletion | `scenarios_integrity::b05_signatures_and_whole_pair_deletion_do_not_prove_teff_validity` |
| B06 | Main-only workflows under remote policy | `scenarios_integrity::b06_main_only_workflows_refuse_feature_branch` |
| B07 | Implementation group: recovery authorization and mechanism | `scenarios_integrity::b07_recovery_restore_from_commit_and_post_recovery_commit`, `scenarios_integrity::b07_recovery_remove_discussion_preserves_unrelated_and_commits`, `scenarios_integrity::b07_recovery_accept_current_bytes_adds_audit_and_commits`, `scenarios_integrity::b07_recovery_requires_actor_reason_and_explicit_mode`, `scenarios_integrity::b07_recovery_refuses_malformed_xml_and_bad_targets`, `scenarios_integrity::b07_recovery_atomic_failure_preserves_original_bytes` |
| B08 | CI locations and process details | `channels::generated_checks_are_read_only_and_preserve_input_order`, `crates/teff-cli/tests/cli.rs::b08_process_preserves_argument_order_alias_display_and_exit_codes`, `scenarios_integrity::b08_ci_aliases_and_repeated_inputs_preserve_status_aggregation` |
| B09 | Implementation group: explicit recovery policy | `scenarios_integrity::b09_ordinary_operations_refused_until_explicit_recovery_commits` |

B07 and B09 are implementation groups for the recovery behaviors in A27 and A28.

## Channel scope and exceptions

A25 requires rendered-UI and MCP equivalence for identical copies, including
stale-revision and corrupt-target cases.

`tests/a25_ui.rs` drives the real Tauri/WebKitGTK desktop window through
`WebKitWebDriver` (no desktop command wrappers and no human interaction) and
pairs comment, reply, accept/apply, and signed snapshot commits with the same
MCP tool calls on an identical repository copy. It also covers, in the real
UI:

- corrupt-target refusal: the quarantine banner, a refused `Save Snapshot`
  leaving bytes and HEAD unchanged, and the matching MCP `domain_refusal` and
  `validation_error`;
- the direct-edit anchor exception: the rendered editor's direct edit keeps the
  discussion synchronized while MCP `direct_edit` desyncs it, with equal body
  bytes;
- external-change reload and stale refusal: the desktop watcher reloads an MCP
  mutation so the UI never reuses the old token, and MCP still rejects that
  stale token with `stale_content_token` without mutating bytes.

The suite is opt-in locally because it needs a graphical session and a built
desktop binary; the `a25-ui` CI job runs the same suite under Xvfb with
`DBus`, `WebKitWebDriver`, and the Vite dev server:

```sh
cargo build -p teff-desktop
TEFF_A25_UI=1 cargo test -p teff-scenarios --test a25_ui -- --nocapture --test-threads=1
```

It starts its own Vite dev server when port 1420 is not served, uses a fresh
WebView data directory per run, and kills the app and driver processes on exit.

The paired command-wrapper tests remain in `channels.rs` and compare body,
public Markdown, semantic discussion and proposal state, conflicts, root
presence and integrity, stable roots, refusals, and commit eligibility,
including the paired stale-revision and corrupt-target refusal matrix. UUIDv7
generated IDs, event ordering, event-order-dependent summaries, dynamic root
digests, and adapter error envelopes are normalized or asserted separately.
The desktop `direct_edit` command uses `desktop_direct_edit`; MCP uses
`direct_edit`. Their anchor behavior is an intentional exception.
Remote authorization, branch protection, credentials, hooks, and signature
trust remain external limitations.
