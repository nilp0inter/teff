use teff_format::{
    Anchor, DiagnosticKind, Discussion, Document, EventElement, TargetStatus, encode,
    fragment_sha1, marker_token,
};
use teff_merge::{
    BodyChoice, ConflictPlan, ConflictReport, DiscussionChoice, DiscussionConflictKind, MergeError,
    MergeOutcome, ResolveError, Side, merge_with, resolve_with,
};

const D1: &str = "0190a5e0-0000-7000-8000-0000000000a1";
const D2: &str = "0190a5e0-0000-7000-8000-0000000000b2";
const O1: &str = "0190a5e0-0000-7000-8000-0000000000c1";
const O2: &str = "0190a5e0-0000-7000-8000-0000000000c2";
const E0: &str = "0190a5e0-0000-7000-8000-0000000000e1";
const E1: &str = "0190a5e0-0000-7000-8000-0000000000e2";
const E2: &str = "0190a5e0-0000-7000-8000-0000000000e3";
const E3: &str = "0190a5e0-0000-7000-8000-0000000000e4";
const E_COLLISION: &str = "0190a5e0-0000-7000-8000-0000000000e5";

fn render_summary(
    discussion_id: &str,
    occurrence: &str,
    anchor: &Anchor,
    events: &[EventElement],
) -> Result<String, MergeError> {
    let event_ids: Vec<String> = events
        .iter()
        .map(|event| event.id().expect("test event has a valid id").to_string())
        .collect();
    Ok(format!(
        "Rendered {discussion_id} {occurrence} bytes={} events={}",
        anchor.byte_length,
        event_ids.join(",")
    ))
}

fn fail_summary(_: &str, _: &str, _: &Anchor, _: &[EventElement]) -> Result<String, MergeError> {
    Err(MergeError::SummaryRenderer(
        "renderer should not be called".into(),
    ))
}

fn merge_docs(base: &[u8], ours: &[u8], theirs: &[u8]) -> Result<MergeOutcome, MergeError> {
    merge_with(base, ours, theirs, render_summary)
}

fn event(id: &str, kind: &str, text: &str) -> EventElement {
    EventElement::new(
        "teff-event",
        vec![
            ("id".to_string(), id.to_string()),
            ("kind".to_string(), kind.to_string()),
            ("text".to_string(), text.to_string()),
        ],
    )
    .expect("valid event")
}

fn discussion(
    id: &str,
    occurrence: &str,
    summary: &str,
    selection: &[u8],
    events: Vec<EventElement>,
) -> Discussion {
    Discussion::new(
        id,
        occurrence,
        summary,
        Anchor::new(0, selection.len(), fragment_sha1(selection)),
        events,
    )
    .expect("valid discussion")
}

fn bytes_of(body: &str, discussions: &[Discussion]) -> Vec<u8> {
    encode(body.as_bytes(), discussions).expect("encode valid document")
}

fn expect_clean(result: Result<MergeOutcome, MergeError>) -> Vec<u8> {
    match result.expect("merge should not fail") {
        MergeOutcome::Clean(bytes) => bytes,
        MergeOutcome::Conflicts(report) => panic!("unexpected conflicts: {report:?}"),
    }
}

fn expect_conflicts(result: Result<MergeOutcome, MergeError>) -> ConflictReport {
    match result.expect("merge should return a report") {
        MergeOutcome::Conflicts(report) => report,
        MergeOutcome::Clean(bytes) => {
            panic!(
                "unexpected clean merge: {}",
                String::from_utf8_lossy(&bytes)
            )
        }
    }
}

fn assert_valid_document(bytes: &[u8]) -> Document {
    let document = Document::parse(bytes);
    assert!(
        document.is_valid(),
        "invalid merged document: {:?}",
        document.diagnostics()
    );
    for record in document.discussions() {
        assert!(record.root_valid, "discussion root must be valid");
        assert_eq!(record.stored_root, record.computed_root);
    }
    document
}

#[test]
fn independent_body_edits_merge_cleanly() {
    let base: &[u8] = b"one\ntwo\nthree\n";
    let ours: &[u8] = b"ONE\ntwo\nthree\n";
    let theirs: &[u8] = b"one\ntwo\nTHREE\n";

    let bytes = expect_clean(merge_docs(base, ours, theirs));

    assert_eq!(bytes.as_slice(), b"ONE\ntwo\nTHREE\n");
    assert_valid_document(&bytes);
}

#[test]
fn identical_body_edits_coalesce() {
    let base: &[u8] = b"one\ntwo\nthree\n";
    let changed: &[u8] = b"one\nTWO\nthree\n";

    let bytes = expect_clean(merge_docs(base, changed, changed));

    assert_eq!(bytes.as_slice(), changed);
    assert_valid_document(&bytes);
}

#[test]
fn conflicting_body_edits_return_explicit_hunks() {
    let base: &[u8] = b"one\ntwo\nthree\n";
    let ours: &[u8] = b"one\nOURS\nthree\n";
    let theirs: &[u8] = b"one\nTHEIRS\nthree\n";

    let report = expect_conflicts(merge_docs(base, ours, theirs));

    assert!(report.definitions.is_empty());
    assert_eq!(report.body.len(), 1);
    let hunk = &report.body[0];
    assert_eq!(hunk.base.as_slice(), &b"two\n"[..]);
    assert_eq!(hunk.ours.as_slice(), &b"OURS\n"[..]);
    assert_eq!(hunk.theirs.as_slice(), &b"THEIRS\n"[..]);
}

#[test]
fn independent_discussions_merge_without_touching_each_other() {
    let body = format!(
        "Claim one{} and claim two{}.\n",
        marker_token(D1),
        marker_token(D2)
    );
    let base_d1 = discussion(
        D1,
        O1,
        "First discussion.",
        b"Claim one",
        vec![event(E0, "comment", "base one")],
    );
    let base_d2 = discussion(
        D2,
        O2,
        "Second discussion.",
        b"claim two",
        vec![event(E3, "comment", "base two")],
    );
    let ours_d1 = discussion(
        D1,
        O1,
        "First discussion.",
        b"Claim one",
        vec![
            event(E0, "comment", "base one"),
            event(E1, "comment", "ours one"),
        ],
    );
    let theirs_d2 = discussion(
        D2,
        O2,
        "Second discussion.",
        b"claim two",
        vec![
            event(E3, "comment", "base two"),
            event(E2, "comment", "theirs two"),
        ],
    );
    let base = bytes_of(&body, &[base_d1.clone(), base_d2.clone()]);
    let ours = bytes_of(&body, &[ours_d1, base_d2.clone()]);
    let theirs = bytes_of(&body, &[base_d1.clone(), theirs_d2]);

    let bytes = expect_clean(merge_with(&base, &ours, &theirs, fail_summary));
    let parsed = assert_valid_document(&bytes);

    let merged_d1 = parsed.discussion(D1).expect("D1");
    assert_eq!(merged_d1.summary, "First discussion.");
    assert_eq!(
        merged_d1.events,
        vec![
            event(E0, "comment", "base one"),
            event(E1, "comment", "ours one")
        ]
    );
    assert!(merged_d1.root_valid);
    assert_ne!(merged_d1.stored_root, base_d1.root);

    let merged_d2 = parsed.discussion(D2).expect("D2");
    assert_eq!(merged_d2.summary, "Second discussion.");
    assert_eq!(
        merged_d2.events,
        vec![
            event(E2, "comment", "theirs two"),
            event(E3, "comment", "base two")
        ]
    );
    assert!(merged_d2.root_valid);
    assert_ne!(merged_d2.stored_root, base_d2.root);
}

#[test]
fn one_sided_reply_preserves_changed_summary_without_renderer() {
    let body = format!("Claim one{}.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let ours_d = discussion(
        D1,
        O1,
        "Ours reply summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E1, "comment", "ours reply"),
        ],
    );
    let theirs_d = discussion(
        D1,
        O1,
        "Theirs reply summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E2, "comment", "theirs reply"),
        ],
    );
    let base = bytes_of(&body, std::slice::from_ref(&base_d));
    let ours = bytes_of(&body, std::slice::from_ref(&ours_d));
    let theirs = bytes_of(&body, &[theirs_d]);

    let ours_clean = expect_clean(merge_with(&base, &ours, &base, fail_summary));
    let ours_parsed = assert_valid_document(&ours_clean);
    let ours_record = ours_parsed.discussion(D1).expect("D1");
    assert_eq!(ours_record.summary, "Ours reply summary.");
    assert_eq!(
        ours_record.events,
        vec![
            event(E0, "comment", "base"),
            event(E1, "comment", "ours reply")
        ]
    );

    let theirs_clean = expect_clean(merge_with(&base, &base, &theirs, fail_summary));
    let theirs_parsed = assert_valid_document(&theirs_clean);
    let theirs_record = theirs_parsed.discussion(D1).expect("D1");
    assert_eq!(theirs_record.summary, "Theirs reply summary.");
    assert_eq!(
        theirs_record.events,
        vec![
            event(E0, "comment", "base"),
            event(E2, "comment", "theirs reply")
        ]
    );
    assert_eq!(ours_clean, bytes_of(&body, &[ours_d]));
}

#[test]
fn compatible_both_side_replies_render_summary_from_merged_events() {
    let body = format!("Claim one{}.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let ours_d = discussion(
        D1,
        O1,
        "Ours stored summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E1, "comment", "ours reply"),
        ],
    );
    let theirs_d = discussion(
        D1,
        O1,
        "Theirs stored summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E2, "comment", "theirs reply"),
        ],
    );
    let base = bytes_of(&body, &[base_d]);
    let ours = bytes_of(&body, &[ours_d]);
    let theirs = bytes_of(&body, &[theirs_d]);

    let bytes = expect_clean(merge_docs(&base, &ours, &theirs));
    let parsed = assert_valid_document(&bytes);
    let record = parsed.discussion(D1).expect("D1");
    let expected_events = vec![
        event(E0, "comment", "base"),
        event(E1, "comment", "ours reply"),
        event(E2, "comment", "theirs reply"),
    ];
    let expected_summary = render_summary(
        D1,
        O1,
        &Anchor::new(0, 9, fragment_sha1(b"Claim one")),
        &expected_events,
    )
    .expect("renderer");

    assert_eq!(record.summary, expected_summary);
    assert_ne!(record.summary, "Ours stored summary.");
    assert_ne!(record.summary, "Theirs stored summary.");
    assert_eq!(record.events, expected_events.clone());
    assert!(record.root_valid);

    let expected = discussion(D1, O1, &expected_summary, b"Claim one", expected_events);
    assert_eq!(bytes, bytes_of(&body, &[expected]));
}

#[test]
fn summary_renderer_errors_propagate() {
    let body = format!("Claim one{}.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let ours_d = discussion(
        D1,
        O1,
        "Ours stored summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E1, "comment", "ours reply"),
        ],
    );
    let theirs_d = discussion(
        D1,
        O1,
        "Theirs stored summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E2, "comment", "theirs reply"),
        ],
    );
    let base = bytes_of(&body, &[base_d]);
    let ours = bytes_of(&body, &[ours_d]);
    let theirs = bytes_of(&body, &[theirs_d]);

    let failure =
        |_: &str, _: &str, _: &Anchor, _: &[EventElement]| -> Result<String, MergeError> {
            Err(MergeError::SummaryRenderer("render failed".into()))
        };
    let error = merge_with(&base, &ours, &theirs, failure).expect_err("renderer must fail");

    assert_eq!(error, MergeError::SummaryRenderer("render failed".into()));
}

#[test]
fn identical_events_and_anchor_with_different_summaries_conflict() {
    let body = format!("Claim one{}.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let ours_d = discussion(
        D1,
        O1,
        "Ours summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E1, "comment", "shared reply"),
        ],
    );
    let theirs_d = discussion(
        D1,
        O1,
        "Theirs summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E1, "comment", "shared reply"),
        ],
    );
    let base = bytes_of(&body, &[base_d]);
    let ours = bytes_of(&body, &[ours_d]);
    let theirs = bytes_of(&body, &[theirs_d]);

    let report = expect_conflicts(merge_with(&base, &ours, &theirs, fail_summary));

    assert!(report.body.is_empty());
    assert_eq!(report.definitions.len(), 1);
    let conflict = &report.definitions[0];
    assert_eq!(conflict.discussion_id, D1);
    match &conflict.kind {
        DiscussionConflictKind::Summary { base, ours, theirs } => {
            assert_eq!(base.as_deref(), Some("Base summary."));
            assert_eq!(ours, "Ours summary.");
            assert_eq!(theirs, "Theirs summary.");
        }
        other => panic!("unexpected conflict kind: {other:?}"),
    }
}

#[test]
fn same_event_id_different_content_is_a_structured_conflict() {
    let body = format!("Claim one{}.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "One discussion.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let ours_d = discussion(
        D1,
        O1,
        "One discussion.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E_COLLISION, "comment", "ours"),
        ],
    );
    let theirs_d = discussion(
        D1,
        O1,
        "One discussion.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E_COLLISION, "comment", "theirs"),
        ],
    );
    let base = bytes_of(&body, &[base_d]);
    let ours = bytes_of(&body, &[ours_d]);
    let theirs = bytes_of(&body, &[theirs_d]);

    let report = expect_conflicts(merge_with(&base, &ours, &theirs, fail_summary));

    assert!(report.body.is_empty());
    assert_eq!(report.definitions.len(), 1);
    let conflict = &report.definitions[0];
    assert_eq!(conflict.discussion_id, D1);
    match &conflict.kind {
        DiscussionConflictKind::EventIdCollision {
            event_id,
            ours,
            theirs,
        } => {
            assert_eq!(event_id, E_COLLISION);
            assert_eq!(ours, &event(E_COLLISION, "comment", "ours"));
            assert_eq!(theirs, &event(E_COLLISION, "comment", "theirs"));
        }
        other => panic!("unexpected conflict kind: {other:?}"),
    }
}

#[test]
fn delete_versus_modify_is_an_explicit_conflict() {
    let body = format!("Claim one{} tail.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "One discussion.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let base = bytes_of(&body, &[base_d]);
    let ours = b"Claim one tail.\n\n".to_vec();
    let theirs_d = discussion(
        D1,
        O1,
        "Changed summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let theirs = bytes_of(&body, &[theirs_d]);

    let report = expect_conflicts(merge_with(&base, &ours, &theirs, fail_summary));

    assert!(report.body.is_empty());
    assert_eq!(report.definitions.len(), 1);
    assert_eq!(report.definitions[0].discussion_id, D1);
    assert_eq!(
        report.definitions[0].kind,
        DiscussionConflictKind::DeleteVsModify
    );
}

#[test]
fn cleanup_versus_reply_is_classified_without_summary_equality() {
    let body = format!("Claim one{} tail.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let base = bytes_of(&body, &[base_d]);
    let ours = b"Claim one tail.\n\n".to_vec();
    let theirs_d = discussion(
        D1,
        O1,
        "Reply-derived summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E1, "comment", "concurrent reply"),
        ],
    );
    let theirs = bytes_of(&body, &[theirs_d]);

    let report = expect_conflicts(merge_with(&base, &ours, &theirs, fail_summary));

    assert!(report.body.is_empty());
    assert_eq!(report.definitions.len(), 1);
    assert_eq!(report.definitions[0].discussion_id, D1);
    assert_eq!(
        report.definitions[0].kind,
        DiscussionConflictKind::CleanupVsReply
    );
}

#[test]
fn invalid_inputs_return_typed_errors() {
    let valid: &[u8] = b"ok\n";
    let orphan = format!("orphan{}.\n", marker_token(D1)).into_bytes();

    for side in [Side::Base, Side::Ours, Side::Theirs] {
        let result = match side {
            Side::Base => merge_docs(&orphan, valid, valid),
            Side::Ours => merge_docs(valid, &orphan, valid),
            Side::Theirs => merge_docs(valid, valid, &orphan),
        };
        match result {
            Err(MergeError::Input(error)) => {
                assert_eq!(error.side, side);
                assert!(!error.diagnostics.is_empty());
            }
            other => panic!("expected input error for {side:?}, got {other:?}"),
        }
    }

    let bad_utf8: &[u8] = b"invalid\xff\n";
    match merge_docs(valid, bad_utf8, valid) {
        Err(MergeError::Input(error)) => {
            assert_eq!(error.side, Side::Ours);
            assert!(!error.diagnostics.is_empty());
        }
        other => panic!("expected input error, got {other:?}"),
    }

    let d = discussion(
        D1,
        O1,
        "Document.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let good_body = format!("Claim one{}.\n", marker_token(D1));
    let raw = bytes_of(&good_body, std::slice::from_ref(&d));
    let text = String::from_utf8(raw).expect("canonical UTF-8");
    let bad_root = text
        .replacen(&d.root.to_hex(), &"0".repeat(40), 1)
        .into_bytes();
    match merge_docs(&bad_root, valid, valid) {
        Err(MergeError::Input(error)) => {
            assert_eq!(error.side, Side::Base);
            assert!(
                error
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch)
            );
        }
        other => panic!("expected root-mismatch input error, got {other:?}"),
    }
}

#[test]
fn marker_movement_is_merged_while_anchor_roots_remain_valid() {
    let base_body = format!("allow or allow{}.\n", marker_token(D1));
    let moved_body = format!("allow{} or allow.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Marker movement.",
        b"allow",
        vec![event(E0, "comment", "base")],
    );
    let base = bytes_of(&base_body, std::slice::from_ref(&base_d));
    let ours = bytes_of(&moved_body, &[base_d]);
    let theirs_d = discussion(
        D1,
        O1,
        "Updated summary.",
        b"allow",
        vec![event(E0, "comment", "base"), event(E1, "comment", "reply")],
    );
    let theirs = bytes_of(&base_body, &[theirs_d]);

    let bytes = expect_clean(merge_with(&base, &ours, &theirs, fail_summary));
    let parsed = assert_valid_document(&bytes);
    let record = parsed.discussion(D1).expect("D1");

    assert_eq!(record.anchor.marker_endpoint, 5);
    assert_eq!(record.target_status, TargetStatus::Synced);
    assert_eq!(record.summary, "Updated summary.");
    assert_eq!(
        record.events,
        vec![event(E0, "comment", "base"), event(E1, "comment", "reply")]
    );
    assert!(record.root_valid);
    assert!(bytes.starts_with(moved_body.as_bytes()));
}

#[test]
fn clean_merge_recomputes_roots_only_after_semantic_merge() {
    let body = format!("Claim one{}.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let ours_d = discussion(
        D1,
        O1,
        "Ours stored summary.",
        b"Claim one",
        vec![event(E0, "comment", "base"), event(E1, "comment", "ours")],
    );
    let theirs_d = discussion(
        D1,
        O1,
        "Theirs stored summary.",
        b"Claim one",
        vec![event(E0, "comment", "base"), event(E2, "comment", "theirs")],
    );
    let base = bytes_of(&body, std::slice::from_ref(&base_d));
    let ours = bytes_of(&body, &[ours_d]);
    let theirs = bytes_of(&body, &[theirs_d]);

    let bytes = expect_clean(merge_docs(&base, &ours, &theirs));
    let parsed = assert_valid_document(&bytes);
    let record = parsed.discussion(D1).expect("D1");
    let merged_events = vec![
        event(E0, "comment", "base"),
        event(E1, "comment", "ours"),
        event(E2, "comment", "theirs"),
    ];
    let rendered_summary = render_summary(
        D1,
        O1,
        &Anchor::new(0, 9, fragment_sha1(b"Claim one")),
        &merged_events,
    )
    .expect("renderer");
    let expected = discussion(D1, O1, &rendered_summary, b"Claim one", merged_events);

    assert_eq!(record.summary, rendered_summary);
    assert_eq!(record.stored_root, record.computed_root);
    assert_eq!(record.stored_root, expected.root);
    assert_ne!(record.stored_root, base_d.root);
}

#[test]
fn resolve_body_conflicts_with_explicit_hunk_choices() {
    let base: &[u8] = b"one\ntwo\nthree\n";
    let ours: &[u8] = b"one\nOURS\nthree\n";
    let theirs: &[u8] = b"one\nTHEIRS\nthree\n";

    let ours_plan = ConflictPlan::new().choose_body(0, BodyChoice::Ours);
    let ours_resolved =
        resolve_with(base, ours, theirs, &ours_plan, render_summary).expect("resolve ours");
    assert_eq!(ours_resolved.as_slice(), ours);
    assert_valid_document(&ours_resolved);

    let theirs_plan = ConflictPlan::new().choose_body(0, BodyChoice::Theirs);
    let theirs_resolved =
        resolve_with(base, ours, theirs, &theirs_plan, render_summary).expect("resolve theirs");
    assert_eq!(theirs_resolved.as_slice(), theirs);
    assert_valid_document(&theirs_resolved);

    let base_plan = ConflictPlan::new().choose_body(0, BodyChoice::Base);
    let base_resolved =
        resolve_with(base, ours, theirs, &base_plan, render_summary).expect("resolve base");
    assert_eq!(base_resolved.as_slice(), base);
    assert_valid_document(&base_resolved);
}

#[test]
fn resolve_clean_documents_produces_valid_canonical_output() {
    let body = format!("Claim one{}.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let ours_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base"), event(E1, "comment", "reply")],
    );
    let base = bytes_of(&body, std::slice::from_ref(&base_d));
    let ours = bytes_of(&body, std::slice::from_ref(&ours_d));
    let theirs = bytes_of(&body, std::slice::from_ref(&base_d));

    let expected = expect_clean(merge_docs(&base, &ours, &theirs));
    let resolved = resolve_with(&base, &ours, &theirs, &ConflictPlan::new(), render_summary)
        .expect("resolve clean merge");
    assert_eq!(resolved, expected);
    let parsed = assert_valid_document(&resolved);
    let record = parsed.discussion(D1).expect("D1");
    assert!(record.root_valid);
    assert_eq!(record.summary, "Base summary.");
    assert_eq!(
        record.events,
        vec![event(E0, "comment", "base"), event(E1, "comment", "reply")]
    );
}

#[test]
fn resolve_delete_versus_modify_and_typed_marker_error() {
    let body = format!("Claim one{} tail.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let base = bytes_of(&body, std::slice::from_ref(&base_d));
    let ours = b"Claim one tail.\n\n".to_vec();
    let theirs_d = discussion(
        D1,
        O1,
        "Changed summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let theirs = bytes_of(&body, std::slice::from_ref(&theirs_d));

    let report = expect_conflicts(merge_docs(&base, &ours, &theirs));
    assert!(
        report
            .definitions
            .iter()
            .any(|conflict| conflict.kind == DiscussionConflictKind::DeleteVsModify)
    );

    let delete_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Delete);
    let deleted = resolve_with(&base, &ours, &theirs, &delete_plan, render_summary)
        .expect("delete resolution");
    let parsed = assert_valid_document(&deleted);
    assert!(parsed.discussions().is_empty());
    assert_eq!(parsed.body(), &b"Claim one tail.\n\n"[..]);

    let ours_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Ours);
    let ours_deleted = resolve_with(&base, &ours, &theirs, &ours_plan, render_summary)
        .expect("ours deletion resolution");
    assert_eq!(ours_deleted, deleted);

    let theirs_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Theirs);
    let error = resolve_with(&base, &ours, &theirs, &theirs_plan, render_summary)
        .expect_err("missing marker for chosen discussion");
    assert!(matches!(
        &error,
        ResolveError::MarkerAssociation {
            discussion_id: Some(id),
            ..
        } if id == D1
    ));
}

#[test]
fn resolve_event_collision_chooses_immutable_event_side_and_unions_rest() {
    let body = format!("Claim one{}.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let ours_d = discussion(
        D1,
        O1,
        "Ours summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E1, "comment", "ours unique"),
            event(E_COLLISION, "comment", "ours collision"),
        ],
    );
    let theirs_d = discussion(
        D1,
        O1,
        "Theirs summary.",
        b"Claim one",
        vec![
            event(E0, "comment", "base"),
            event(E2, "comment", "theirs unique"),
            event(E_COLLISION, "comment", "theirs collision"),
        ],
    );
    let base = bytes_of(&body, std::slice::from_ref(&base_d));
    let ours = bytes_of(&body, std::slice::from_ref(&ours_d));
    let theirs = bytes_of(&body, std::slice::from_ref(&theirs_d));

    let report = expect_conflicts(merge_docs(&base, &ours, &theirs));
    assert!(report.definitions.iter().any(|conflict| matches!(
        &conflict.kind,
        DiscussionConflictKind::EventIdCollision { event_id, .. } if event_id == E_COLLISION
    )));

    let ours_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Ours);
    let resolved = resolve_with(&base, &ours, &theirs, &ours_plan, render_summary)
        .expect("resolve event collision ours");
    let parsed = assert_valid_document(&resolved);
    let record = parsed.discussion(D1).expect("D1");
    let ours_events = vec![
        event(E0, "comment", "base"),
        event(E1, "comment", "ours unique"),
        event(E2, "comment", "theirs unique"),
        event(E_COLLISION, "comment", "ours collision"),
    ];
    assert_eq!(record.events, ours_events);
    let rendered_summary = render_summary(
        D1,
        O1,
        &Anchor::new(0, 9, fragment_sha1(b"Claim one")),
        &ours_events,
    )
    .expect("renderer");
    assert_eq!(record.summary, rendered_summary);
    let expected = discussion(D1, O1, &rendered_summary, b"Claim one", ours_events);
    assert_eq!(resolved, bytes_of(&body, std::slice::from_ref(&expected)));

    let theirs_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Theirs);
    let resolved = resolve_with(&base, &ours, &theirs, &theirs_plan, render_summary)
        .expect("resolve event collision theirs");
    let parsed = assert_valid_document(&resolved);
    let record = parsed.discussion(D1).expect("D1");
    assert_eq!(
        record.events,
        vec![
            event(E0, "comment", "base"),
            event(E1, "comment", "ours unique"),
            event(E2, "comment", "theirs unique"),
            event(E_COLLISION, "comment", "theirs collision"),
        ]
    );
}

#[test]
fn resolve_summary_conflict_selects_side_summary_and_recomputes_root() {
    let body = format!("Claim one{}.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let ours_d = discussion(
        D1,
        O1,
        "Ours summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let theirs_d = discussion(
        D1,
        O1,
        "Theirs summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let base = bytes_of(&body, std::slice::from_ref(&base_d));
    let ours = bytes_of(&body, std::slice::from_ref(&ours_d));
    let theirs = bytes_of(&body, std::slice::from_ref(&theirs_d));

    let report = expect_conflicts(merge_docs(&base, &ours, &theirs));
    assert!(
        report
            .definitions
            .iter()
            .any(|conflict| matches!(&conflict.kind, DiscussionConflictKind::Summary { .. }))
    );

    let ours_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Ours);
    let ours_resolved = resolve_with(&base, &ours, &theirs, &ours_plan, render_summary)
        .expect("resolve summary ours");
    let parsed = assert_valid_document(&ours_resolved);
    let record = parsed.discussion(D1).expect("D1");
    assert_eq!(record.summary, "Ours summary.");
    assert_eq!(record.stored_root, record.computed_root);
    assert_eq!(record.stored_root, ours_d.root);

    let theirs_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Theirs);
    let theirs_resolved = resolve_with(&base, &ours, &theirs, &theirs_plan, render_summary)
        .expect("resolve summary theirs");
    let parsed = assert_valid_document(&theirs_resolved);
    let record = parsed.discussion(D1).expect("D1");
    assert_eq!(record.summary, "Theirs summary.");
    assert_eq!(record.stored_root, theirs_d.root);
}

#[test]
fn resolve_marker_association_conflict_deduplicates_or_deletes_markers() {
    let base_body = "allow\nmiddle\nallow\n\n";
    let base = bytes_of(base_body, &[]);
    let discussion = discussion(
        D1,
        O1,
        "Marker conflict.",
        b"allow",
        vec![event(E0, "comment", "marker")],
    );
    let ours_body = format!("allow{}\nmiddle\nallow\n", marker_token(D1));
    let theirs_body = format!("allow\nmiddle\nallow{}\n", marker_token(D1));
    let ours = bytes_of(&ours_body, std::slice::from_ref(&discussion));
    let theirs = bytes_of(&theirs_body, std::slice::from_ref(&discussion));

    let report = expect_conflicts(merge_docs(&base, &ours, &theirs));
    assert!(report.body.is_empty());
    assert!(report.definitions.iter().any(|conflict| {
        conflict.discussion_id == D1
            && matches!(
                conflict.kind,
                DiscussionConflictKind::MarkerAssociation { .. }
            )
    }));

    let ours_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Ours);
    let resolved = resolve_with(&base, &ours, &theirs, &ours_plan, render_summary)
        .expect("resolve duplicate markers ours");
    let parsed = assert_valid_document(&resolved);
    assert_eq!(parsed.discussions().len(), 1);
    let record = parsed.discussion(D1).expect("D1");
    assert_eq!(record.anchor.marker_endpoint, 5);
    assert_eq!(record.target_status, TargetStatus::Synced);
    assert!(
        String::from_utf8(resolved)
            .expect("utf8")
            .starts_with(&ours_body)
    );

    let theirs_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Theirs);
    let resolved = resolve_with(&base, &ours, &theirs, &theirs_plan, render_summary)
        .expect("resolve duplicate markers theirs");
    let parsed = assert_valid_document(&resolved);
    let record = parsed.discussion(D1).expect("D1");
    assert_eq!(record.anchor.marker_endpoint, 18);
    assert_eq!(record.target_status, TargetStatus::Synced);
    assert!(
        String::from_utf8(resolved)
            .expect("utf8")
            .starts_with(&theirs_body)
    );

    let delete_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Delete);
    let resolved = resolve_with(&base, &ours, &theirs, &delete_plan, render_summary)
        .expect("resolve duplicate markers delete");
    let parsed = assert_valid_document(&resolved);
    assert!(parsed.discussions().is_empty());
    assert_eq!(parsed.body(), base_body.as_bytes());

    let base_plan = ConflictPlan::new().choose_discussion(D1, DiscussionChoice::Base);
    let error = resolve_with(&base, &ours, &theirs, &base_plan, render_summary)
        .expect_err("base unavailable");
    assert_eq!(
        error,
        ResolveError::UnavailableChoice {
            discussion_id: D1.to_string(),
            choice: DiscussionChoice::Base,
        }
    );
}

#[test]
fn resolve_rejects_missing_and_extra_plan_choices() {
    let base: &[u8] = b"one\ntwo\nthree\n";
    let ours: &[u8] = b"one\nOURS\nthree\n";
    let theirs: &[u8] = b"one\nTHEIRS\nthree\n";

    let missing = resolve_with(base, ours, theirs, &ConflictPlan::new(), render_summary)
        .expect_err("missing body choice");
    assert_eq!(missing, ResolveError::MissingBodyChoice { index: 0 });

    let extra = ConflictPlan::new()
        .choose_body(0, BodyChoice::Ours)
        .choose_body(1, BodyChoice::Theirs);
    let extra =
        resolve_with(base, ours, theirs, &extra, render_summary).expect_err("extra body choice");
    assert_eq!(extra, ResolveError::ExtraBodyChoice { index: 1 });

    let clean_extra = ConflictPlan::new().choose_body(0, BodyChoice::Ours);
    let clean_extra = resolve_with(
        b"clean\n",
        b"clean\n",
        b"clean\n",
        &clean_extra,
        render_summary,
    )
    .expect_err("extra body choice on clean merge");
    assert_eq!(clean_extra, ResolveError::ExtraBodyChoice { index: 0 });

    let body = format!("Claim one{}.\n", marker_token(D1));
    let base_d = discussion(
        D1,
        O1,
        "Base summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let ours_d = discussion(
        D1,
        O1,
        "Ours summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let theirs_d = discussion(
        D1,
        O1,
        "Theirs summary.",
        b"Claim one",
        vec![event(E0, "comment", "base")],
    );
    let base = bytes_of(&body, std::slice::from_ref(&base_d));
    let ours = bytes_of(&body, std::slice::from_ref(&ours_d));
    let theirs = bytes_of(&body, std::slice::from_ref(&theirs_d));

    let missing_discussion =
        resolve_with(&base, &ours, &theirs, &ConflictPlan::new(), render_summary)
            .expect_err("missing discussion choice");
    assert_eq!(
        missing_discussion,
        ResolveError::MissingDiscussionChoice {
            discussion_id: D1.to_string(),
        }
    );

    let extra_discussion = ConflictPlan::new()
        .choose_discussion(D1, DiscussionChoice::Ours)
        .choose_discussion(D2, DiscussionChoice::Theirs);
    let extra_discussion = resolve_with(&base, &ours, &theirs, &extra_discussion, render_summary)
        .expect_err("extra discussion choice");
    assert_eq!(
        extra_discussion,
        ResolveError::ExtraDiscussionChoice {
            discussion_id: D2.to_string(),
        }
    );
}
