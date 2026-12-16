# Teff functional scenario suite

Black-box executable coverage for `model/FUNCTIONAL_SCENARIOS.md`, driven
through the final `teff-service`, `teff-format`, `teff-core`, `teff-git`, and
`teff-merge` APIs with temporary documents and signed temporary Git repos.

Run with:

```sh
direnv exec . cargo test -p teff-scenarios
```

UI/MCP-specific scenarios are intentionally owned by their crates rather than
stubbed here. Policy-dependent scenarios assert the documented typed refusal.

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
| A25 | UI and MCP same domain result | External: `crates/teff-mcp/tests/handler.rs` and `crates/teff-desktop/tests/commands.rs` |
| A26 | Raw preservation and public Markdown | `scenarios_edit::a26_raw_preservation_and_public_markdown_view` |
| B01 | Opposed verdicts on one proposal | `scenarios_integrity::b01_opposed_verdicts_are_refused_as_unsettled_policy` |
| B02 | Partial overlap application | `scenarios_integrity::b02_partial_overlap_application_has_typed_refusal` |
| B03 | Publication cleanup versus reply | `scenarios_integrity::b03_cleanup_versus_concurrent_reply_is_typed_refusal` |
| B04 | Merge without common-base provenance | `scenarios_integrity::b04_merge_without_provenance_is_typed_refusal` |
| B05 | Git signatures, history, whole-pair deletion | `scenarios_integrity::b05_signatures_and_whole_pair_deletion_do_not_prove_teff_validity` |
| B06 | Main-only workflows under remote policy | `scenarios_integrity::b06_main_only_workflows_refuse_feature_branch` |
| B07 | Recovery authorization and mechanism | `scenarios_integrity::b07_recovery_restore_from_commit_and_post_recovery_commit`, `scenarios_integrity::b07_recovery_remove_discussion_preserves_unrelated_and_commits`, `scenarios_integrity::b07_recovery_accept_current_bytes_adds_audit_and_commits`, `scenarios_integrity::b07_recovery_requires_actor_reason_and_explicit_mode`, `scenarios_integrity::b07_recovery_refuses_malformed_xml_and_bad_targets`, `scenarios_integrity::b07_recovery_atomic_failure_preserves_original_bytes` |
| B08 | CI locations and process details | `scenarios_integrity::b08_ci_aliases_and_repeated_inputs_preserve_status_aggregation` |
| B09 | Explicit recovery policy | `scenarios_integrity::b09_ordinary_operations_refused_until_explicit_recovery_commits` |
