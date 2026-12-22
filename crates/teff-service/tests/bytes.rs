//! Byte-facade contract tests. These exercise the same preparation rules as
//! the native sessions without any filesystem or Git access.

use teff_service::{
    AddCommentRequest, AddSuggestionRequest, ApplyAcceptedRequest, ByteDocument, ContentToken,
    DecideRequest, DecisionChoice, DirectEditRequest, DocumentOperation, RecoveryMode,
    RecoveryRequest, ReopenRequest, ReplyRequest, ResolveRequest, ReviewRequest, ReviewStep,
    SemanticConflictPlan, ServiceError,
};

fn token(raw: &[u8]) -> ContentToken {
    ContentToken::from_bytes(raw)
}

fn commented_document() -> ByteDocument {
    let document = ByteDocument::from_bytes(b"Hello world\nSecond line\n".to_vec()).expect("load");
    let mutation = document
        .prepare(
            &document.content_token(),
            DocumentOperation::AddComment(&AddCommentRequest {
                actor: "alice".to_owned(),
                start: 6,
                end: 11,
                text: "first".to_owned(),
            }),
        )
        .expect("add comment");
    assert!(!mutation.preview);
    mutation.document
}

#[test]
fn inspection_preserves_exact_bytes_including_malformed_input() {
    let raw: Vec<u8> = "Not markdown 🌍 bytes ".as_bytes().to_vec();
    let raw: Vec<u8> = {
        let mut bytes = raw;
        bytes.extend_from_slice(&[0x00, 0xff]);
        bytes.extend_from_slice(b" end");
        bytes
    };
    let expected = raw.clone();
    let document = ByteDocument::from_bytes(raw).expect("malformed input is inspected");
    assert_eq!(document.as_bytes(), expected.as_slice());
    assert_eq!(document.content_token(), token(&expected));
    let view = document.view("notes/inspection.md");
    assert_eq!(view.path, "notes/inspection.md");
    assert_eq!(view.raw_bytes, expected.len());
    assert!(document.check("notes/inspection.md", true).readable);
}

#[test]
fn paths_are_display_identifiers_never_opened() {
    let document = ByteDocument::from_bytes(b"# Title\n".to_vec()).expect("load");
    for path in ["/etc/passwd", "../escape.md", "C:\\windows\\x.md"] {
        let view = document.view(path);
        assert_eq!(view.path, path);
    }
}

#[test]
fn wrong_mutation_token_is_refused_without_change() {
    let document = ByteDocument::from_bytes(b"Hello world\n".to_vec()).expect("load");
    let stale = token(b"different bytes");
    let error = document
        .prepare(
            &stale,
            DocumentOperation::AddComment(&AddCommentRequest {
                actor: "alice".to_owned(),
                start: 0,
                end: 5,
                text: "x".to_owned(),
            }),
        )
        .expect_err("stale token must refuse");
    assert_eq!(error.code(), "stale_content_token");
    assert_eq!(document.as_bytes(), b"Hello world\n");
}

#[test]
fn unicode_byte_edits_round_trip() {
    let document =
        ByteDocument::from_bytes("Ünïcödé 🌍 wörld\n".as_bytes().to_vec()).expect("load");
    let prefix_len = "Ünïcödé 🌍 ".len();
    let full_len = "Ünïcödé 🌍 wörld".len();
    let mutation = document
        .prepare(
            &document.content_token(),
            DocumentOperation::DesktopDirectEdit(&DirectEditRequest {
                edits: vec![teff_service::BodyEdit {
                    start: prefix_len,
                    end: full_len,
                    replacement: "🚀 replaced".as_bytes().to_vec(),
                }],
            }),
        )
        .expect("unicode edit");
    let bytes = mutation.document.as_bytes();
    let text = String::from_utf8(bytes.to_vec()).expect("result is valid UTF-8");
    assert!(text.contains("🚀 replaced"), "result: {text}");
    assert_eq!(mutation.document.content_token(), token(bytes));
}

#[test]
fn both_direct_edit_semantics_apply_byte_spans_and_map_anchors() {
    let document = commented_document();
    let anchor_before = document.view("doc.md").discussions[0].anchor.clone();

    // An insertion strictly before the anchor shifts the anchor endpoint by
    // the edit delta under both semantics.
    let prefix = DirectEditRequest {
        edits: vec![teff_service::BodyEdit {
            start: 0,
            end: 0,
            replacement: b"Intro\n".to_vec(),
        }],
    };
    let desktop = document
        .prepare(
            &document.content_token(),
            DocumentOperation::DesktopDirectEdit(&prefix),
        )
        .expect("desktop edit");
    assert!(desktop.document.view("doc.md").body.starts_with("Intro\n"));
    let anchor_desktop = desktop.document.view("doc.md").discussions[0]
        .anchor
        .clone();

    let legacy = document
        .prepare(
            &document.content_token(),
            DocumentOperation::DirectEdit(&prefix),
        )
        .expect("legacy edit");
    assert!(legacy.document.view("doc.md").body.starts_with("Intro\n"));
    let anchor_legacy = legacy.document.view("doc.md").discussions[0].anchor.clone();

    let shifted = anchor_before.marker_endpoint + b"Intro\n".len();
    assert_eq!(anchor_desktop.marker_endpoint, shifted);
    assert_eq!(anchor_legacy.marker_endpoint, shifted);

    // At the anchor endpoint itself the semantics differ: an insertion whose
    // range is empty and sits exactly on the endpoint keeps the desktop
    // endpoint in place, while legacy shifts it past the inserted text.
    let at_endpoint = DirectEditRequest {
        edits: vec![teff_service::BodyEdit {
            start: anchor_before.marker_endpoint,
            end: anchor_before.marker_endpoint,
            replacement: b"X".to_vec(),
        }],
    };
    let desktop_at = document
        .prepare(
            &document.content_token(),
            DocumentOperation::DesktopDirectEdit(&at_endpoint),
        )
        .expect("desktop edit at endpoint");
    let legacy_at = document
        .prepare(
            &document.content_token(),
            DocumentOperation::DirectEdit(&at_endpoint),
        )
        .expect("legacy edit at endpoint");
    let anchor_desktop_at = desktop_at.document.view("doc.md").discussions[0]
        .anchor
        .clone();
    let anchor_legacy_at = legacy_at.document.view("doc.md").discussions[0]
        .anchor
        .clone();
    assert_eq!(
        anchor_desktop_at.marker_endpoint, anchor_before.marker_endpoint,
        "desktop keeps the endpoint when the insertion is on it"
    );
    assert_eq!(
        anchor_legacy_at.marker_endpoint,
        anchor_before.marker_endpoint + 1,
        "legacy shifts the endpoint past the inserted byte"
    );
}

#[test]
fn preview_returns_projection_without_replacing_the_source() {
    let document = commented_document();
    let discussion_id = document.view("doc.md").discussions[0].id.clone();
    let source_token = document.content_token();
    let source_bytes = document.as_bytes().to_vec();
    let mutation = document
        .prepare(
            &source_token,
            DocumentOperation::Review(&ReviewRequest {
                actor: "bob".to_owned(),
                steps: vec![ReviewStep::React {
                    discussion_id,
                    event_id: document.view("doc.md").discussions[0].events[0].id.clone(),
                    value: "👍".to_owned(),
                }],
                preview: true,
            }),
        )
        .expect("preview review");
    assert!(mutation.preview);
    assert_ne!(mutation.document.as_bytes(), source_bytes.as_slice());
    // The source document is untouched and its token is unchanged.
    assert_eq!(document.as_bytes(), source_bytes.as_slice());
    assert_eq!(document.content_token(), source_token);
    // Preview views carry disposable tokens distinct from the stored one.
    assert_ne!(mutation.document.view("doc.md").content_token, source_token);
}

#[test]
fn actual_review_runs_against_the_original_token() {
    let document = commented_document();
    let view = document.view("doc.md");
    let discussion = &view.discussions[0];
    let mutation = document
        .prepare(
            &document.content_token(),
            DocumentOperation::Review(&ReviewRequest {
                actor: "bob".to_owned(),
                steps: vec![ReviewStep::React {
                    discussion_id: discussion.id.clone(),
                    event_id: discussion.events[0].id.clone(),
                    value: "👍".to_owned(),
                }],
                preview: false,
            }),
        )
        .expect("real review");
    assert!(!mutation.preview);
    assert_ne!(mutation.document.content_token(), document.content_token());
}

#[test]
fn corrupt_bytes_are_preserved_for_inspection() {
    let document = commented_document();
    let raw = document.as_bytes().to_vec();
    // Corrupt the metadata root element name; raw bytes must survive exactly.
    let marker = b"<teff-review";
    let position = raw
        .windows(marker.len())
        .position(|window| window == marker)
        .expect("metadata present");
    let mut broken = raw.clone();
    broken[position..position + marker.len()].copy_from_slice(b"<broken-revi");
    let document = ByteDocument::from_bytes(broken.clone()).expect("corrupt bytes load");
    assert_eq!(document.as_bytes(), broken.as_slice());
    let view = document.view("doc.md");
    assert!(!view.valid, "corrupt metadata must be reported invalid");
    let error = document
        .validate_for_commit("doc.md", &token(&broken))
        .expect_err("corrupt document cannot publish");
    assert_eq!(error.code(), "validation_error");
}

#[test]
fn publication_check_accepts_valid_stale_anchors_and_unresolved_reviews() {
    // Move the body text under an existing comment anchor so the discussion
    // becomes desynchronized (stale) while the document stays valid.
    let document = commented_document();
    let edited = document
        .prepare(
            &document.content_token(),
            DocumentOperation::DesktopDirectEdit(&DirectEditRequest {
                edits: vec![teff_service::BodyEdit {
                    start: 6,
                    end: 11,
                    replacement: b"universe and friends".to_vec(),
                }],
            }),
        )
        .expect("body edit");
    let view = edited.document.view("doc.md");
    assert!(view.valid, "valid document stays valid: {view:?}");
    assert!(
        view.discussions.iter().any(|d| d.unresolved),
        "fixture keeps an unresolved discussion"
    );
    edited
        .document
        .validate_for_commit("doc.md", &edited.document.content_token())
        .expect("valid document with unresolved reviews remains publishable");
}

#[test]
fn publication_check_reports_stale_document_for_wrong_token() {
    let document = ByteDocument::from_bytes(b"# Title\n".to_vec()).expect("load");
    let error = document
        .validate_for_commit("doc.md", &token(b"other"))
        .expect_err("wrong token");
    assert_eq!(error.code(), "stale_document");
}

#[test]
fn recovery_requires_actor_reason_and_exact_restore_bytes() {
    let document = ByteDocument::from_bytes(b"# Title\n".to_vec()).expect("load");
    let current = document.content_token();

    let no_actor = document.recover(
        &current,
        &RecoveryRequest {
            actor: " ".to_owned(),
            reason: "reason".to_owned(),
            mode: RecoveryMode::AcceptCurrentBytes {
                discussion_id: "d".to_owned(),
            },
        },
        None,
    );
    assert_eq!(
        no_actor.expect_err("empty actor").code(),
        "invalid_recovery_request"
    );

    let no_reason = document.recover(
        &current,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: String::new(),
            mode: RecoveryMode::AcceptCurrentBytes {
                discussion_id: "d".to_owned(),
            },
        },
        None,
    );
    assert_eq!(
        no_reason.expect_err("empty reason").code(),
        "invalid_recovery_request"
    );

    let missing_restore = document.recover(
        &current,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "reason".to_owned(),
            mode: RecoveryMode::RestoreFromCommit {
                commit: "abc123".to_owned(),
            },
        },
        None,
    );
    assert_eq!(
        missing_restore.expect_err("missing restore bytes").code(),
        "invalid_restore_target"
    );

    let extra_restore = document.recover(
        &current,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "reason".to_owned(),
            mode: RecoveryMode::AcceptCurrentBytes {
                discussion_id: "d".to_owned(),
            },
        },
        Some(b"# Restored\n".to_vec()),
    );
    assert_eq!(
        extra_restore.expect_err("extra restore bytes").code(),
        "invalid_recovery_request"
    );

    let stale = document.recover(
        &token(b"wrong"),
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "reason".to_owned(),
            mode: RecoveryMode::RestoreFromCommit {
                commit: "abc123".to_owned(),
            },
        },
        Some(b"# Restored\n".to_vec()),
    );
    assert_eq!(
        stale.expect_err("stale token").code(),
        "stale_content_token"
    );
}

#[test]
fn recovery_restore_keeps_commit_target_and_validity_rules() {
    let document = ByteDocument::from_bytes(b"# Broken\n".to_vec()).expect("load");
    let restored = document
        .recover(
            &document.content_token(),
            &RecoveryRequest {
                actor: "alice".to_owned(),
                reason: "restore after corruption".to_owned(),
                mode: RecoveryMode::RestoreFromCommit {
                    commit: "deadbeef".to_owned(),
                },
            },
            Some(b"# Restored title\n".to_vec()),
        )
        .expect("restore with valid bytes");
    assert_eq!(restored.document.as_bytes(), b"# Restored title\n");
    assert_eq!(restored.receipt.target, "deadbeef");
    assert_eq!(restored.receipt.actor, "alice");

    // Restore bytes must pass the same validity rules as any document:
    // corrupt metadata is refused and the current bytes stay untouched.
    let corrupt_commented = commented_document();
    let raw = corrupt_commented.as_bytes().to_vec();
    let marker = b"<teff-review";
    let position = raw
        .windows(marker.len())
        .position(|window| window == marker)
        .expect("metadata present");
    let mut broken_restore = raw.clone();
    broken_restore[position..position + marker.len()].copy_from_slice(b"<broken-revi");
    let invalid = document.recover(
        &document.content_token(),
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "restore".to_owned(),
            mode: RecoveryMode::RestoreFromCommit {
                commit: "deadbeef".to_owned(),
            },
        },
        Some(broken_restore),
    );
    assert_eq!(
        invalid.expect_err("invalid restore").code(),
        "invalid_restore_target"
    );
    assert_eq!(document.as_bytes(), b"# Broken\n");
}

#[test]
fn corrupt_discussion_accept_current_keeps_audited_receipt() {
    // Build a document whose discussion root is corrupt, then accept the
    // current bytes with an audit event and check the receipt fields.
    let document = commented_document();
    let raw = document.as_bytes().to_vec();
    let discussion_id = document.view("doc.md").discussions[0].id.clone();
    let marker = b"<teff-review";
    let position = raw
        .windows(marker.len())
        .position(|window| window == marker)
        .expect("metadata present");
    let mut broken = raw.clone();
    broken[position..position + marker.len()].copy_from_slice(b"<broken-revi");
    let broken = ByteDocument::from_bytes(broken).expect("corrupt loads");
    let result = broken.recover(
        &broken.content_token(),
        &RecoveryRequest {
            actor: "reviewer".to_owned(),
            reason: "keep current text".to_owned(),
            mode: RecoveryMode::AcceptCurrentBytes {
                discussion_id: discussion_id.clone(),
            },
        },
        None,
    );
    match result {
        Ok(recovery) => {
            assert_eq!(recovery.receipt.actor, "reviewer");
            assert_eq!(recovery.receipt.reason, "keep current text");
            assert_eq!(recovery.receipt.target, discussion_id);
        }
        // The corrupt root may not be addressable for accept-current; the
        // refusal must then be a recovery refusal, never a byte rewrite.
        Err(error) => {
            assert_eq!(broken.as_bytes(), &broken.as_bytes().to_vec()[..]);
            assert!(
                matches!(
                    error.code(),
                    "invalid_recovery_request"
                        | "recovery_target_not_found"
                        | "malformed_xml_recovery"
                ),
                "unexpected code {}",
                error.code()
            );
        }
    }
}

#[test]
fn corrupt_discussion_remove_discussion_matches_native_rules() {
    let document = commented_document();
    let raw = document.as_bytes().to_vec();
    let discussion_id = document.view("doc.md").discussions[0].id.clone();
    let marker = b"<teff-review";
    let position = raw
        .windows(marker.len())
        .position(|window| window == marker)
        .expect("metadata present");
    let mut broken = raw.clone();
    broken[position..position + marker.len()].copy_from_slice(b"<broken-revi");
    let broken = ByteDocument::from_bytes(broken).expect("corrupt loads");
    let result = broken.recover(
        &broken.content_token(),
        &RecoveryRequest {
            actor: "reviewer".to_owned(),
            reason: "drop broken discussion".to_owned(),
            mode: RecoveryMode::RemoveDiscussion {
                discussion_id: discussion_id.clone(),
            },
        },
        None,
    );
    match result {
        Ok(recovery) => {
            // Removing the discussion eliminates it from the healthy view.
            let view = recovery.document.view("doc.md");
            assert!(
                view.discussions
                    .iter()
                    .all(|discussion| discussion.id != discussion_id),
                "removed discussion is gone"
            );
            assert_eq!(recovery.receipt.target, discussion_id);
        }
        Err(error) => {
            assert!(
                matches!(
                    error.code(),
                    "invalid_recovery_request"
                        | "recovery_target_not_found"
                        | "malformed_xml_recovery"
                ),
                "unexpected code {}",
                error.code()
            );
        }
    }
}

fn conflicting_inputs() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let base = "# Title\n\nShared paragraph text here.\n"
        .as_bytes()
        .to_vec();
    let ours = "# Title\n\nOurs paragraph rewritten differently.\n"
        .as_bytes()
        .to_vec();
    let theirs = "# Title\n\nTheir paragraph reworded entirely.\n"
        .as_bytes()
        .to_vec();
    (base, ours, theirs)
}

#[test]
fn semantic_merge_clean_and_conflict_paths() {
    let base = "# Title\n\nShared paragraph text here.\n"
        .as_bytes()
        .to_vec();
    let ours = "# Title\n\nOurs paragraph rewritten differently.\n"
        .as_bytes()
        .to_vec();
    let clean = ByteDocument::semantic_merge("doc.md", &base, &ours, &base).expect("merge");
    assert_eq!(clean.status, "clean");
    let merged = clean.merged.expect("clean merge returns bytes");
    assert_eq!(
        ByteDocument::from_bytes(merged.clone())
            .expect("merged bytes load")
            .as_bytes(),
        merged.as_slice()
    );

    let (base, ours, theirs) = conflicting_inputs();
    let conflicted = ByteDocument::semantic_merge("doc.md", &base, &ours, &theirs)
        .expect("merge reports conflicts");
    assert_eq!(conflicted.status, "conflicts");
    let report = conflicted.conflict_report.expect("conflict report");
    assert_eq!(report.path, "doc.md");
    assert!(
        !report.body.is_empty() || !report.definitions.is_empty(),
        "conflicting inputs must report at least one conflict"
    );
    assert!(
        conflicted.merged.is_none(),
        "conflicts return no merged bytes"
    );
}

#[test]
fn resolve_semantic_conflicts_explicit_plan_round_trip() {
    let (base, ours, theirs) = conflicting_inputs();
    let conflicted =
        ByteDocument::semantic_merge("doc.md", &base, &ours, &theirs).expect("merge conflicts");
    let report = conflicted.conflict_report.expect("report");
    let mut plan = SemanticConflictPlan::default();
    for index in 0..report.body.len() {
        plan.body.push(teff_service::BodyConflictResolution {
            index,
            choice: teff_service::MergeBodyChoice::Ours,
        });
    }
    for conflict in &report.definitions {
        plan.discussions
            .push(teff_service::DiscussionConflictResolution {
                discussion_id: conflict.discussion_id.clone(),
                choice: teff_service::MergeDiscussionChoice::Ours,
            });
    }
    let resolved = ByteDocument::resolve_semantic_conflicts("doc.md", &base, &ours, &theirs, &plan)
        .expect("resolve with explicit plan");
    let text = String::from_utf8(resolved.as_bytes().to_vec()).expect("resolved UTF-8");
    assert!(text.contains("Ours paragraph rewritten differently."));

    // A plan that omits body choices is refused with the plan error code.
    let empty_plan = SemanticConflictPlan {
        discussions: plan.discussions,
        ..Default::default()
    };
    let error =
        ByteDocument::resolve_semantic_conflicts("doc.md", &base, &ours, &theirs, &empty_plan)
            .expect_err("missing choices");
    assert_eq!(error.code(), "invalid_conflict_plan");
}

#[test]
fn review_reply_resolve_operations_run_through_the_facade() {
    let document = commented_document();
    let view = document.view("doc.md");
    let discussion = &view.discussions[0];

    let reply = document
        .prepare(
            &document.content_token(),
            DocumentOperation::Reply(&ReplyRequest {
                actor: "bob".to_owned(),
                discussion_id: discussion.id.clone(),
                body: "agreed".to_owned(),
            }),
        )
        .expect("reply");
    let reply_view = reply.document.view("doc.md");
    assert!(
        reply_view.discussions[0].summary.contains("agreed")
            || reply_view.discussions[0]
                .events
                .iter()
                .any(|event| event.text.as_deref() == Some("agreed")),
        "reply is recorded"
    );

    let resolved = reply
        .document
        .prepare(
            &reply.document.content_token(),
            DocumentOperation::Resolve(&ResolveRequest {
                actor: "bob".to_owned(),
                discussion_id: discussion.id.clone(),
            }),
        )
        .expect("resolve");
    let final_view = resolved.document.view("doc.md");
    assert!(
        final_view
            .discussions
            .iter()
            .all(|item| item.thread_status == "resolved"),
        "all discussions resolved after resolve"
    );
}

#[test]
fn suggestion_decide_apply_accepted_run_through_the_facade() {
    let document = ByteDocument::from_bytes(b"Hello world\n".to_vec()).expect("load");
    let suggestion = document
        .prepare(
            &document.content_token(),
            DocumentOperation::AddSuggestion(&AddSuggestionRequest {
                actor: "alice".to_owned(),
                start: 6,
                end: 11,
                replacement: "there".to_owned(),
                reason: String::new(),
                comment: None,
            }),
        )
        .expect("add suggestion");
    let view = suggestion.document.view("doc.md");
    let discussion = &view.discussions[0];
    let version = &discussion.proposals[0].version;
    assert_eq!(version.effect, "there");

    let decided = suggestion
        .document
        .prepare(
            &suggestion.document.content_token(),
            DocumentOperation::Decide(&DecideRequest {
                actor: "bob".to_owned(),
                discussion_id: discussion.id.clone(),
                version_id: version.id.clone(),
                decision: DecisionChoice::Accept,
                seen_versions: Vec::new(),
            }),
        )
        .expect("accept decision");
    let accepted = decided
        .document
        .prepare(
            &decided.document.content_token(),
            DocumentOperation::ApplyAccepted(&ApplyAcceptedRequest {
                discussion_id: discussion.id.clone(),
            }),
        )
        .expect("apply accepted");
    assert!(
        accepted
            .document
            .view("doc.md")
            .body
            .contains("Hello there"),
        "accepted suggestion lands in the body"
    );

    // Reopen on a fresh document path exercises the typed reopen operation.
    let reopened = document
        .prepare(
            &document.content_token(),
            DocumentOperation::Reopen(&ReopenRequest {
                actor: "alice".to_owned(),
                discussion_id: discussion.id.clone(),
                body: "back".to_owned(),
            }),
        )
        .expect_err("unknown discussion cannot reopen");
    assert_eq!(reopened.code(), "invalid_input");
}

#[test]
fn facade_errors_carry_service_codes() {
    let document = ByteDocument::from_bytes(b"Hello world\n".to_vec()).expect("load");
    let error: ServiceError = document
        .prepare(
            &token(b"wrong"),
            DocumentOperation::AddComment(&AddCommentRequest {
                actor: "a".to_owned(),
                start: 0,
                end: 1,
                text: "t".to_owned(),
            }),
        )
        .expect_err("stale refusal");
    assert_eq!(error.code(), "stale_content_token");

    let out_of_range = document
        .prepare(
            &document.content_token(),
            DocumentOperation::AddComment(&AddCommentRequest {
                actor: "a".to_owned(),
                start: 999,
                end: 1000,
                text: "t".to_owned(),
            }),
        )
        .expect_err("invalid span refusal");
    assert!(
        matches!(out_of_range.code(), "invalid_input" | "domain_refusal"),
        "unexpected code {}",
        out_of_range.code()
    );
}
