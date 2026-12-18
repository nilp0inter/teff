use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use teff_core::{
    ActorId, Body, CommonBase, DecisionKind, DiscussionId, DiscussionRecord, DomainError,
    Document as CoreDocument, Effect, History, OccurrenceId, ProposalVersion, RefusalReason,
    Revision, State, SubmittedEvent, UnsettledPolicy, merge_from_common_base,
};
use teff_format::{
    Anchor, DiagnosticKind, Document, RecordHealth, TargetStatus, encode, marker_token,
};
use teff_fuzz::history::check_core_history;
use teff_fuzz::format::{
    FixtureMutation, MutationOp, apply_fixture_mutation, assert_format_invariants,
    check_fixture_mutation, decode_fixture_mutation,
};
use teff_fuzz::merge::{check_merge_parts, decode_merge_parts};
use teff_fuzz::service::check_service_external;
use teff_fuzz::{FIXTURE_FILES, VALID_FIXTURE_FILES};
use teff_service::TeffService;

fn corpus_seeds(target: &str) -> Vec<(String, Vec<u8>)> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("corpus")
        .join(target);
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&directory)
        .unwrap_or_else(|error| panic!("read corpus {}: {error}", directory.display()))
        .map(|entry| entry.expect("corpus entry").path())
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "corpus {target} must not be empty");
    paths
        .into_iter()
        .map(|path| {
            let name = path
                .file_name()
                .expect("corpus filename")
                .to_string_lossy()
                .into_owned();
            let bytes = std::fs::read(&path).expect("read corpus seed");
            (name, bytes)
        })
        .collect()
}

#[test]
fn all_fixtures_preserve_parse_invariants() {
    for (name, fixture) in FIXTURE_FILES {
        let document = Document::parse(fixture);
        assert_format_invariants(fixture, &document);
        let expected_valid = VALID_FIXTURE_FILES
            .iter()
            .any(|(valid_name, _)| valid_name == name);
        assert_eq!(
            document.is_valid(),
            expected_valid,
            "fixture {name} validity mismatch: {:?}",
            document.diagnostics()
        );
        assert_eq!(Document::parse(fixture), document, "fixture {name} parse is nondeterministic");
    }
}

#[test]
fn valid_fixture_mutations_preserve_invariants_at_every_offset() {
    let sampled: &[(MutationOp, &[u8])] = &[
        (MutationOp::Xor, &[0x5a]),
        (MutationOp::Delete, &[]),
        (MutationOp::Insert, b" "),
        (MutationOp::Truncate, &[]),
    ];
    for (name, fixture) in VALID_FIXTURE_FILES {
        for offset in 0..fixture.len() {
            let mutation = FixtureMutation {
                op: MutationOp::Replace,
                offset,
                payload: &[0xff],
            };
            let result = std::panic::catch_unwind(|| check_fixture_mutation(fixture, &mutation));
            assert!(
                result.is_ok(),
                "replacement mutation failed for {name} offset={offset}"
            );
        }
        for offset in (0..fixture.len()).step_by(16) {
            for (op, payload) in sampled {
                let mutation = FixtureMutation {
                    op: *op,
                    offset,
                    payload,
                };
                let result = std::panic::catch_unwind(|| check_fixture_mutation(fixture, &mutation));
                assert!(
                    result.is_ok(),
                    "mutation invariant failed for {name} op={op:?} offset={offset}"
                );
            }
        }
        for op in [MutationOp::Insert, MutationOp::Truncate] {
            let mutation = FixtureMutation {
                op,
                offset: fixture.len(),
                payload: b"x",
            };
            let result = std::panic::catch_unwind(|| check_fixture_mutation(fixture, &mutation));
            assert!(
                result.is_ok(),
                "end-offset mutation failed for {name} op={op:?}"
            );
        }
    }
}

#[test]
fn service_external_mutations_never_write_and_classify() {
    let directory = tempfile::Builder::new()
        .prefix("teff-fuzz-regression-")
        .tempdir()
        .expect("tempdir");
    let path: PathBuf = directory.path().join("document.md");
    for (name, fixture) in VALID_FIXTURE_FILES {
        let _ = name;
        check_service_external(fixture, &path);
    }
    let (_, valid) = VALID_FIXTURE_FILES
        .iter()
        .find(|(name, _)| *name == "valid.md")
        .expect("valid fixture");
    for offset in (0..valid.len()).step_by(16) {
        let mut mutated = valid.to_vec();
        mutated[offset] ^= 0x5a;
        check_service_external(&mutated, &path);
    }
}

#[test]
fn format_parse_corpus_preserves_invariants() {
    for (name, bytes) in corpus_seeds("format_parse") {
        let document = Document::parse(&bytes);
        assert_format_invariants(&bytes, &document);
        let _ = name;
    }
}

#[test]
fn fixture_mutation_corpus_preserves_invariants() {
    for (name, bytes) in corpus_seeds("fixture_mutation") {
        let Some((_fixture, fixture, mutation)) = decode_fixture_mutation(&bytes) else {
            panic!("seed {name} failed mutation decode");
        };
        let result = std::panic::catch_unwind(|| check_fixture_mutation(fixture, &mutation));
        assert!(result.is_ok(), "fixture mutation seed {name} failed invariants");
    }
}

#[test]
fn service_external_corpus_classifies_without_writes() {
    let directory = tempfile::Builder::new()
        .prefix("teff-fuzz-corpus-service-")
        .tempdir()
        .expect("tempdir");
    let path = directory.path().join("document.md");
    for (_name, bytes) in corpus_seeds("service_external") {
        check_service_external(&bytes, &path);
    }
}

#[test]
fn merge_triple_corpus_never_returns_invalid_clean_bytes() {
    for (name, bytes) in corpus_seeds("merge_triple") {
        let parts = decode_merge_parts(&bytes);
        let result =
            std::panic::catch_unwind(|| check_merge_parts(parts.base, parts.ours, parts.theirs));
        assert!(result.is_ok(), "merge seed {name} failed invariants");
    }
}

#[test]
fn core_history_corpus_preserves_event_laws() {
    for (name, bytes) in corpus_seeds("core_history") {
        let result = std::panic::catch_unwind(|| check_core_history(&bytes));
        assert!(result.is_ok(), "history seed {name} failed laws");
    }
}

const MATRIX_D1: &str = "0190a5e0-0000-7000-8000-0000000000a1";
const MATRIX_D2: &str = "0190a5e0-0000-7000-8000-0000000000a2";
const MATRIX_O1: &str = "0190a5e0-0000-7000-8000-0000000000c1";
const MATRIX_O2: &str = "0190a5e0-0000-7000-8000-0000000000c2";
const MATRIX_V1: &str = "0190a5e0-0000-7000-8000-0000000000f1";
const MATRIX_V2: &str = "0190a5e0-0000-7000-8000-0000000000f2";
const MATRIX_E1: &str = "0190a5e0-0000-7000-8000-0000000000e1";
const MATRIX_E2: &str = "0190a5e0-0000-7000-8000-0000000000e2";
const MATRIX_E3: &str = "0190a5e0-0000-7000-8000-0000000000e3";
const MATRIX_E4: &str = "0190a5e0-0000-7000-8000-0000000000e4";

fn fixture_bytes(name: &str) -> &'static [u8] {
    FIXTURE_FILES
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, bytes)| *bytes)
        .expect("named fixture")
}

fn assert_external_valid(path: &Path, bytes: &[u8], stale: bool) {
    check_service_external(bytes, path);
    let view = TeffService::open_document(path).expect("open valid external mutation");
    assert!(view.valid);
    assert_eq!(view.has_stale, stale);
    assert_eq!(fs::read(path).expect("read external mutation").as_slice(), bytes);
}

fn assert_external_invalid(path: &Path, bytes: &[u8]) {
    check_service_external(bytes, path);
    let view = TeffService::open_document(path).expect("open invalid external mutation");
    assert!(!view.valid);
    assert!(view.quarantine.commit_blocked);
    assert_eq!(fs::read(path).expect("read external mutation").as_slice(), bytes);
}

fn parse_id<T>(value: &str) -> T
where
    T: std::str::FromStr,
    T::Err: std::fmt::Debug,
{
    value.parse().expect("canonical core identifier")
}

fn core_record(id: &str, occurrence: &str, endpoint: usize, fragment: &[u8]) -> DiscussionRecord {
    DiscussionRecord::clean(
        parse_id(id),
        parse_id(occurrence),
        Anchor::for_fragment(endpoint, fragment),
        b"matrix summary".to_vec(),
        false,
    )
}

fn proposal(
    thread: DiscussionId,
    occurrence: OccurrenceId,
    anchor: Anchor,
    effect: &[u8],
    version: &str,
) -> ProposalVersion {
    ProposalVersion {
        id: parse_id(version),
        thread,
        revision: Revision::new(1),
        occurrence,
        anchor,
        effect: Effect::new(effect.to_vec()),
    }
}

fn proposal_event(version: &ProposalVersion, event: &str, actor: &str) -> SubmittedEvent {
    SubmittedEvent::propose(
        parse_id(event),
        ActorId::new(actor),
        version.clone(),
        "matrix proposal",
    )
}

fn decision_event(
    version: &ProposalVersion,
    event: &str,
    actor: &str,
    decision: DecisionKind,
) -> SubmittedEvent {
    SubmittedEvent::decide(
        parse_id(event),
        ActorId::new(actor),
        version.clone(),
        decision,
        BTreeSet::new(),
    )
}

fn accepted_history(
    thread: DiscussionId,
    occurrence: OccurrenceId,
    anchor: Anchor,
    effect: &[u8],
    version: &str,
) -> History {
    let version = proposal(thread, occurrence, anchor, effect, version);
    History::from_events([
        proposal_event(&version, MATRIX_E1, "alice"),
        decision_event(&version, MATRIX_E2, "alice", DecisionKind::Accept),
    ])
    .expect("accepted history")
}

fn history_with(base: &History, event: SubmittedEvent) -> History {
    History::from_events(base.iter().cloned().chain(std::iter::once(event)))
        .expect("history with one additional event")
}

#[test]
fn arbitrary_body_mutations_cover_valid_desync_and_corruption() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("document.md");
    let valid = fixture_bytes("valid.md");

    let cafe = valid
        .windows("Café".len())
        .position(|window| window == "Café".as_bytes())
        .expect("body fragment");
    // Byte zero is inside B2's protected `First claim` fragment. The
    // separator immediately before Café is outside both protected fragments.
    let external = cafe - 1;
    assert_eq!(valid[external], b' ');

    let mut inserted = valid.to_vec();
    inserted.splice(0..0, b"prefix ".iter().copied());
    assert_external_valid(&path, &inserted, false);

    let mut deleted = valid.to_vec();
    deleted.remove(external);
    assert_external_valid(&path, &deleted, false);

    let mut replaced = valid.to_vec();
    replaced[external] = b'X';
    assert_external_valid(&path, &replaced, false);
    let mut target_replaced = valid.to_vec();
    target_replaced[cafe + 4] = 0xa8;
    assert_external_valid(&path, &target_replaced, true);

    let mut target_deleted = valid.to_vec();
    target_deleted.remove(cafe);
    assert_external_valid(&path, &target_deleted, true);

    let mut target_inserted = valid.to_vec();
    // Insert at a UTF-8 boundary so this is a valid desync, not invalid UTF-8.
    target_inserted.splice(cafe + 1..cafe + 1, std::iter::once(b'x'));
    assert_external_valid(&path, &target_inserted, true);

    let original = Document::parse(valid);
    let marker_start = original.discussions()[0].marker_span.start;
    let mut broken = valid.to_vec();
    broken[marker_start] = b'x';
    assert!(!Document::parse(&broken).is_valid());
    assert_external_invalid(&path, &broken);
}

#[test]
fn marker_move_delete_duplicate_and_whole_pair_oracles() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("document.md");
    let base = fixture_bytes("marker-move.md");
    let historical = Document::parse(base);
    assert!(historical.is_valid());
    let before = &historical.discussions()[0];
    let id = before.id.clone();
    let marker = marker_token(&id);
    let text = std::str::from_utf8(base).expect("UTF-8 marker fixture");
    let without = text.replacen(&marker, "", 1);
    let moved = without.replacen("allow or", &format!("allow or{marker}"), 1);
    assert_ne!(moved, without);

    let moved_document = Document::parse(moved.as_bytes());
    assert!(moved_document.is_valid());
    let after = moved_document.discussion(&id).expect("moved discussion");
    assert_eq!(before.stored_root, after.stored_root);
    assert_eq!(before.anchor.expected_sha1, after.anchor.expected_sha1);
    assert_eq!(before.anchor.byte_length, after.anchor.byte_length);
    assert_eq!(after.target_status, TargetStatus::StaleTarget);
    assert_eq!(after.health(), RecordHealth::Desync);
    assert_external_valid(&path, moved.as_bytes(), true);

    assert_external_invalid(&path, without.as_bytes());

    let duplicate_marker = fixture_bytes("duplicate-marker.md");
    let duplicate_marker_document = Document::parse(duplicate_marker);
    assert!(duplicate_marker_document
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.kind == DiagnosticKind::DuplicateMarker));
    assert_external_invalid(&path, duplicate_marker);

    let mut duplicate_definition = base.to_vec();
    duplicate_definition.push(b'\n');
    duplicate_definition.extend_from_slice(&base[before.definition_span.clone()]);
    let duplicate_definition_document = Document::parse(&duplicate_definition);
    assert!(
        duplicate_definition_document
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::DuplicateDefinition),
        "duplicate definition diagnostics: {:?}",
        duplicate_definition_document.diagnostics()
    );
    assert_external_invalid(&path, &duplicate_definition);

    let truncation = FixtureMutation {
        op: MutationOp::Truncate,
        offset: before.marker_span.start,
        payload: &[],
    };
    check_fixture_mutation(base, &truncation);
    let truncated = apply_fixture_mutation(base, &truncation);
    let current = Document::parse(&truncated);
    assert!(current.is_valid());
    assert!(current.discussions().is_empty());
    assert_external_valid(&path, &truncated, false);
}

#[test]
fn invalid_utf8_and_fence_imbalance_are_preserved_and_classified() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("document.md");

    let mut invalid_utf8 = b"plain\n".to_vec();
    invalid_utf8.push(0xff);
    let invalid_utf8_document = Document::parse(&invalid_utf8);
    assert!(invalid_utf8_document
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.kind == DiagnosticKind::InvalidUtf8));
    assert_external_invalid(&path, &invalid_utf8);

    let plain_fence = b"# Title\n\n```md\nplain\n";
    assert!(Document::parse(plain_fence).is_valid());
    assert_external_valid(&path, plain_fence, false);

    let valid = fixture_bytes("valid.md");
    let text = std::str::from_utf8(valid).expect("UTF-8 fixture");
    let broken_fence = text.replacen("    </details>\n", "", 1);
    assert_ne!(broken_fence, text);
    assert!(!Document::parse(broken_fence.as_bytes()).is_valid());
    assert_external_invalid(&path, broken_fence.as_bytes());
}

#[test]
fn metadata_root_mismatch_and_consistent_rewrite_are_distinguished() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("document.md");
    let base = fixture_bytes("marker-move.md");
    let historical = Document::parse(base);
    assert!(historical.is_valid());
    let before = &historical.discussions()[0];
    let old_root = before.stored_root;
    let old_header = format!("[^teff-{}]: {}", before.id, before.summary);
    let new_header = format!(
        "[^teff-{}]: Consistent unsigned summary rewrite",
        before.id
    );
    let text = std::str::from_utf8(base).expect("UTF-8 marker fixture");
    let inconsistent = text.replacen(&old_header, &new_header, 1).into_bytes();
    assert_ne!(inconsistent.as_slice(), base);
    let inconsistent_document = Document::parse(&inconsistent);
    assert!(!inconsistent_document.is_valid());
    assert!(inconsistent_document
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch));
    assert_external_invalid(&path, &inconsistent);

    let body_end = before.definition_span.start;
    let mut rewritten = before.to_discussion();
    rewritten.summary = "Consistent unsigned summary rewrite".to_owned();
    rewritten.recompute_root().expect("recompute root");
    assert_ne!(rewritten.root, old_root);
    let consistent = encode(&base[..body_end], &[rewritten]).expect("encode consistent rewrite");
    let current = Document::parse(&consistent);
    assert!(current.is_valid());
    let after = current.discussion(&before.id).expect("rewritten discussion");
    assert!(after.root_valid);
    assert_ne!(after.stored_root, old_root);
    assert_ne!(after.protected_leaves, before.protected_leaves);
    assert_eq!(after.anchor.expected_sha1, before.anchor.expected_sha1);
    assert_eq!(after.target_status, TargetStatus::Synced);
    assert_external_valid(&path, &consistent, false);
}

#[test]
fn stale_revision_refuses_all_mutations_without_state_change() {
    let body = Body::new(b"aa bb cc\n".to_vec());
    let record = core_record(MATRIX_D1, MATRIX_O1, 5, b"aa bb");
    let id: DiscussionId = parse_id(MATRIX_D1);
    let occurrence: OccurrenceId = parse_id(MATRIX_O1);
    let history = accepted_history(
        id,
        occurrence,
        record.anchor.clone(),
        b"X",
        MATRIX_V1,
    );
    let state = State::new(
        Revision::new(2),
        CoreDocument::parsed(body, vec![record.clone()], true),
    );
    let snapshot = state.clone();
    let edit = state
        .edit_record(Revision::new(1), record)
        .expect_err("stale edit must refuse");
    let apply = state
        .apply_accepted_effect(Revision::new(1), &history, id)
        .expect_err("stale apply must refuse");
    let commit = state
        .commit(Revision::new(1))
        .expect_err("stale commit must refuse");
    for error in [edit, apply, commit] {
        assert!(matches!(
            error,
            DomainError::Refused(RefusalReason::StaleRevision { .. })
        ));
    }
    assert_eq!(state, snapshot);
    let committed = state.commit(Revision::new(2)).expect("current commit");
    assert_eq!(committed.revision, Revision::new(3));
    assert_eq!(state, snapshot);
}

#[test]
fn overlapping_and_nested_selections_have_typed_preservation_oracle() {
    for (inner_endpoint, inner_length) in [(8, 5), (4, 2)] {
        let body = Body::new(b"aa bb cc\n".to_vec());
        let outer = core_record(MATRIX_D1, MATRIX_O1, 5, b"aa bb");
        let inner_fragment =
            &body.as_bytes()[inner_endpoint - inner_length..inner_endpoint];
        let inner = core_record(
            MATRIX_D2,
            MATRIX_O2,
            inner_endpoint,
            inner_fragment,
        );
        let id: DiscussionId = parse_id(MATRIX_D1);
        let occurrence: OccurrenceId = parse_id(MATRIX_O1);
        let history = accepted_history(
            id,
            occurrence,
            outer.anchor.clone(),
            b"X",
            MATRIX_V1,
        );
        let state = State::new(
            Revision::new(2),
            CoreDocument::parsed(body, vec![outer, inner], true),
        );
        assert!(state.doc.valid());
        assert!(!state.doc.has_stale());
        let snapshot = state.clone();
        let error = state
            .apply_accepted_effect(Revision::new(2), &history, id)
            .expect_err("overlap must refuse");
        assert!(matches!(
            error,
            DomainError::Unsettled(UnsettledPolicy::PartialOverlapApplication)
        ));
        assert_eq!(state, snapshot);
        assert_eq!(state.doc.records().expect("parsed records").len(), 2);
    }
}

#[test]
fn concurrent_branches_preserve_conflicts_and_compatible_sole_effect() {
    let thread: DiscussionId = parse_id(MATRIX_D1);
    let occurrence: OccurrenceId = parse_id(MATRIX_O1);
    let anchor = Anchor::for_fragment(5, b"aa bb");
    let first = proposal(thread, occurrence, anchor.clone(), b"60", MATRIX_V1);
    let second = proposal(thread, occurrence, anchor, b"45", MATRIX_V2);
    let base = History::from_events([
        proposal_event(&first, MATRIX_E1, "alice"),
        proposal_event(&second, MATRIX_E2, "alice"),
    ])
    .expect("common branch base");
    let left = history_with(
        &base,
        decision_event(&first, MATRIX_E3, "alice", DecisionKind::Accept),
    );
    let right = history_with(
        &base,
        decision_event(&second, MATRIX_E4, "bob", DecisionKind::Accept),
    );
    let common = CommonBase::new(Revision::new(1), base.clone());
    let merged = merge_from_common_base(&common, &left, &right)
        .expect("merge incompatible branches")
        .history;
    let reversed = merge_from_common_base(&common, &right, &left)
        .expect("reverse incompatible branches")
        .history;
    assert_eq!(merged, reversed);
    assert!(merged.is_conflicted(occurrence));
    assert_eq!(merged.sole_applicable_effect(occurrence), None);
    assert_eq!(merged.accepted_effects(occurrence).len(), 2);

    let record = core_record(MATRIX_D1, MATRIX_O1, 5, b"aa bb");
    let state = State::new(
        Revision::new(2),
        CoreDocument::parsed(Body::new(b"aa bb cc\n".to_vec()), vec![record], true),
    );
    let snapshot = state.clone();
    let error = state
        .apply_accepted_effect(Revision::new(2), &merged, thread)
        .expect_err("conflicted branches must not select a winner");
    assert!(matches!(
        error,
        DomainError::Refused(RefusalReason::Conflict { .. })
    ));
    assert_eq!(state, snapshot);

    let same_left = history_with(
        &base,
        decision_event(&first, MATRIX_E3, "alice", DecisionKind::Accept),
    );
    let same_right = history_with(
        &base,
        decision_event(&first, MATRIX_E4, "bob", DecisionKind::Accept),
    );
    let compatible = merge_from_common_base(&common, &same_left, &same_right)
        .expect("merge compatible branches")
        .history;
    let compatible_reversed = merge_from_common_base(&common, &same_right, &same_left)
        .expect("reverse compatible branches")
        .history;
    assert_eq!(compatible, compatible_reversed);
    assert!(!compatible.is_conflicted(occurrence));
    assert_eq!(
        compatible.sole_applicable_effect(occurrence),
        Some(first.effect.clone())
    );
    assert_eq!(
        compatible
            .accepted_contributors(occurrence, &first.effect)
            .len(),
        2
    );
}
