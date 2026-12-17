use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use teff_service::{
    AddCommentRequest, AddSuggestionRequest, ApplyAcceptedRequest, BodyConflictResolution,
    BodyEdit, ContentToken, DecideRequest, DecisionChoice, DirectEditRequest,
    DiscussionConflictResolution, DocumentToken, DocumentView, GitCommitRequest,
    GitFetchMergeRequest, GitPushRequest, MergeBodyChoice, MergeDiscussionChoice, ReattachRequest,
    RecoveryMode, RecoveryRequest, ReopenRequest, ReplyRequest, ResolveRequest,
    ResolveSemanticConflictsRequest, SemanticConflictPlan, SemanticMergeRequest, ServiceError,
    SuggestRequest, TeffService,
};
use tempfile::TempDir;

const AMBIGUOUS: &[u8] = include_bytes!("../../teff-format/tests/fixtures/ambiguous-boundaries.md");
const MALFORMED_XML: &[u8] = include_bytes!("../../teff-format/tests/fixtures/malformed-xml.md");
const ORPHAN: &[u8] = include_bytes!("../../teff-format/tests/fixtures/orphan-marker.md");
const DUPLICATE: &[u8] = include_bytes!("../../teff-format/tests/fixtures/duplicate-marker.md");

fn write_file(dir: &TempDir, name: &str, bytes: &[u8]) -> (PathBuf, DocumentView) {
    let path = dir.path().join(name);
    fs::write(&path, bytes).expect("write document");
    let view = TeffService::open_document(&path).expect("open document");
    (path, view)
}

fn comment(
    path: &Path,
    token: &ContentToken,
    start: usize,
    end: usize,
    text: &str,
) -> DocumentView {
    TeffService::add_comment(
        path,
        token,
        &AddCommentRequest {
            actor: "alice".to_owned(),
            start,
            end,
            text: text.to_owned(),
        },
    )
    .expect("add comment")
}

#[test]
fn caret_comment_reopens_without_a_written_reply() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", "Café here\n".as_bytes());
    let point = "Café".len();
    let view = comment(&path, &view.content_token, point, point, "Add detail here");
    let id = view.discussions[0].id.clone();
    let resolved = TeffService::resolve(
        &path,
        &view.content_token,
        &ResolveRequest {
            actor: "alice".to_owned(),
            discussion_id: id.clone(),
        },
    )
    .expect("resolve caret comment");
    assert_eq!(resolved.discussions[0].thread_status, "resolved");
    TeffService::reopen(
        &path,
        &resolved.content_token,
        &ReopenRequest {
            actor: "bob".to_owned(),
            discussion_id: id,
            body: String::new(),
        },
    )
    .expect("reopen without a message");
    let reopened = TeffService::reload_document(&path).expect("reload");
    let thread = &reopened.discussions[0];
    assert_eq!(thread.thread_status, "reopened");
    assert_eq!(thread.anchor.marker_endpoint, point);
    assert_eq!(thread.anchor.byte_length, 0);
    assert!(thread.synced);
    assert_eq!(thread.events[0].text.as_deref(), Some("Add detail here"));
}

#[test]
fn comment_reply_resolve_reopen_and_direct_edits() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"aa bb cc\n");
    assert!(view.valid);
    assert_eq!(view.body, "aa bb cc\n");

    let view = comment(&path, &view.content_token, 0, 2, "First note");
    assert_eq!(view.discussions.len(), 1);
    let first_id = view.discussions[0].id.clone();
    assert_eq!(view.discussions[0].anchor.marker_endpoint, 2);
    assert_eq!(view.discussions[0].thread_status, "open");
    assert!(!view.discussions[0].summary.contains('\n'));

    let view = TeffService::add_comment(
        &path,
        &view.content_token,
        &AddCommentRequest {
            actor: "bob".to_owned(),
            start: 6,
            end: 8,
            text: "Second note".to_owned(),
        },
    )
    .expect("add second comment");
    assert_eq!(view.discussions.len(), 2);
    let second_id = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != first_id)
        .expect("second discussion")
        .id
        .clone();

    let view = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "alice".to_owned(),
            discussion_id: first_id.clone(),
            body: "A reply".to_owned(),
        },
    )
    .expect("reply");
    let first = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == first_id)
        .unwrap();
    assert!(first.events.iter().any(|event| event.kind == "reply"));

    let view = TeffService::resolve(
        &path,
        &view.content_token,
        &ResolveRequest {
            actor: "alice".to_owned(),
            discussion_id: first_id.clone(),
        },
    )
    .expect("resolve");
    assert_eq!(
        view.discussions
            .iter()
            .find(|discussion| discussion.id == first_id)
            .unwrap()
            .thread_status,
        "resolved"
    );

    let view = TeffService::reopen(
        &path,
        &view.content_token,
        &ReopenRequest {
            actor: "bob".to_owned(),
            discussion_id: first_id.clone(),
            body: "Unseen follow-up".to_owned(),
        },
    )
    .expect("reopen");
    assert_eq!(
        view.discussions
            .iter()
            .find(|discussion| discussion.id == first_id)
            .unwrap()
            .thread_status,
        "reopened"
    );

    let view = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 0,
                replacement: b"XYZ".to_vec(),
            }],
        },
    )
    .expect("direct edit");
    let first = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == first_id)
        .unwrap();
    let second = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == second_id)
        .unwrap();
    assert_eq!(first.anchor.marker_endpoint, 5);
    assert_eq!(second.anchor.marker_endpoint, 11);
    assert!(view.body.starts_with("XYZaa bb cc\n"));
    assert!(view.valid);
    assert!(first.synced && second.synced);
}

#[test]
fn direct_edit_spanning_marker_preserves_marker_and_desyncs() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let discussion_id = view.discussions[0].id.clone();

    let view = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 11,
                replacement: b"Goodbye all".to_vec(),
            }],
        },
    )
    .expect("direct edit spanning marker");
    assert!(view.body.starts_with("Goodbye all\n"));
    let discussion = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .expect("discussion preserved");
    assert_eq!(discussion.anchor.marker_endpoint, 11);
    assert!(!discussion.synced);
    assert_eq!(discussion.health, "desync");
    assert!(view.valid);
    assert!(view.has_stale);
}

#[test]
fn suggest_exact_version_decide_and_apply() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let discussion_id = view.discussions[0].id.clone();

    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hi".to_owned(),
            reason: "shorter".to_owned(),
        },
    )
    .expect("suggest v1");
    let v1 = view.discussions[0].proposals[0].version.id.clone();
    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hey".to_owned(),
            reason: "alternate".to_owned(),
        },
    )
    .expect("suggest v2");
    let v2 = view.discussions[0]
        .proposals
        .iter()
        .find(|proposal| proposal.version.id != v1)
        .unwrap()
        .version
        .id
        .clone();

    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: v1.clone(),
            decision: DecisionChoice::Accept,
            seen_versions: vec![v2.clone()],
        },
    )
    .expect("accept v1");
    let v2_view = view.discussions[0]
        .proposals
        .iter()
        .find(|proposal| proposal.version.id == v2)
        .unwrap();
    assert!(v2_view.superseded);
    assert_eq!(v2_view.verdict, "pending");
    assert!(!v2_view.rejected);

    let view = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: discussion_id.clone(),
        },
    )
    .expect("apply");
    assert!(view.body.starts_with("Hi world\n"));
    assert!(view.valid);
    assert_eq!(view.discussions[0].anchor.marker_endpoint, 2);
    assert!(view.discussions[0].synced);
}

#[test]
fn conflicting_acceptances_refuse_apply() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let discussion_id = view.discussions[0].id.clone();
    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hi".to_owned(),
            reason: "a".to_owned(),
        },
    )
    .expect("suggest v1");
    let v1 = view.discussions[0].proposals[0].version.id.clone();
    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hey".to_owned(),
            reason: "b".to_owned(),
        },
    )
    .expect("suggest v2");
    let v2 = view.discussions[0]
        .proposals
        .iter()
        .find(|proposal| proposal.version.id != v1)
        .unwrap()
        .version
        .id
        .clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: v1,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept v1");
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: v2,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept v2");
    assert!(!view.conflicts.is_empty());
    let before = fs::read(&path).unwrap();
    let error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest { discussion_id },
    )
    .expect_err("conflict must refuse apply");
    assert!(matches!(error, ServiceError::Domain(_)));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn accepted_version_does_not_apply_to_changed_target() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let discussion_id = view.discussions[0].id.clone();
    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hi".to_owned(),
            reason: "shorter".to_owned(),
        },
    )
    .expect("suggest");
    let version_id = view.discussions[0].proposals[0].version.id.clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept");
    let view = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 5,
                replacement: b"Howdy".to_vec(),
            }],
        },
    )
    .expect("external target edit");
    assert_eq!(view.discussions[0].health, "desync");
    assert!(view.valid);
    assert!(view.has_stale);
    let before = fs::read(&path).unwrap();
    let error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest { discussion_id },
    )
    .expect_err("desync must refuse apply");
    assert!(matches!(error, ServiceError::Domain(_)));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn persistent_view_roundtrip_is_serializable() {
    let dir = TempDir::new().expect("tempdir");
    let (_path, view) = write_file(&dir, "doc.md", b"plain\n");
    let json = serde_json::to_string(&view).expect("serialize view");
    assert!(json.contains("content_token"));
}

#[test]
fn stale_content_token_is_rejected_without_writing() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let stale = view.content_token.clone();
    let discussion_id = view.discussions[0].id.clone();
    fs::write(&path, b"plain\n").expect("external edit");
    let before = fs::read(&path).unwrap();
    let error = TeffService::reply(
        &path,
        &stale,
        &ReplyRequest {
            actor: "alice".to_owned(),
            discussion_id,
            body: "late".to_owned(),
        },
    )
    .expect_err("stale token must fail");
    assert!(matches!(error, ServiceError::StaleContentToken { .. }));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn quarantine_preserves_corrupt_bytes_and_allows_unrelated_edit() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"aa bb cc\n");
    let view = comment(&path, &view.content_token, 0, 2, "First note");
    let bad_id = view.discussions[0].id.clone();
    let view = comment(&path, &view.content_token, 6, 8, "Second note");
    let clean_id = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != bad_id)
        .unwrap()
        .id
        .clone();
    let bad_root = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == bad_id)
        .unwrap()
        .root
        .clone()
        .unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    let corrupted = raw.replacen(
        &format!("root=\"{bad_root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
        1,
    );
    assert_ne!(corrupted, raw);
    fs::write(&path, corrupted.as_bytes()).unwrap();
    let bad_segment = definition_segment(corrupted.as_bytes(), &bad_id);

    let view = TeffService::open_document(&path).expect("open corrupt document");
    assert!(!view.valid);
    assert!(view.quarantine.commit_blocked);
    assert!(
        view.discussions
            .iter()
            .any(|discussion| discussion.health == "bad")
    );

    let before_bad_edit = fs::read(&path).unwrap();
    let error = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "alice".to_owned(),
            discussion_id: bad_id.clone(),
            body: "cannot write corrupt".to_owned(),
        },
    )
    .expect_err("corrupt target must be refused");
    assert!(matches!(
        error,
        ServiceError::Domain(_) | ServiceError::QuarantineOverlap { .. }
    ));
    assert_eq!(fs::read(&path).unwrap(), before_bad_edit);

    let view = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id: clean_id,
            body: "unrelated reply".to_owned(),
        },
    )
    .expect("unrelated reply succeeds");
    assert!(
        view.discussions
            .iter()
            .any(|discussion| discussion.health == "bad")
    );
    let after = fs::read(&path).unwrap();
    assert!(
        contains(&after, &bad_segment),
        "quarantined bytes must survive"
    );

    let view = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 0,
                replacement: b"Z".to_vec(),
            }],
        },
    )
    .expect("unrelated direct edit");
    assert!(view.body.starts_with("Zaa bb cc\n"));
    let after = fs::read(&path).unwrap();
    assert!(
        contains(&after, &bad_segment),
        "quarantined bytes must survive"
    );

    let report = TeffService::check_paths(&[&path], false).expect("check");
    assert_eq!(report.code, 1);
    assert!(!view.valid);
}

fn definition_segment(raw: &[u8], id: &str) -> Vec<u8> {
    let text = std::str::from_utf8(raw).unwrap();
    let header = format!("[^teff-{id}]:");
    let start = text.find(&header).expect("definition header");
    let close = text[start..]
        .find("    </details>")
        .expect("definition close")
        + start;
    let end = text[close..]
        .find('\n')
        .map(|offset| close + offset + 1)
        .unwrap_or(text.len());
    raw[start..end].to_vec()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn ambiguous_boundaries_are_read_only() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("ambiguous.md");
    fs::write(&path, AMBIGUOUS).unwrap();
    let view = TeffService::open_document(&path).expect("open ambiguous");
    assert!(view.ambiguous);
    assert!(!view.valid);
    let before = fs::read(&path).unwrap();
    let error = TeffService::add_comment(
        &path,
        &view.content_token,
        &AddCommentRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 1,
            text: "blocked".to_owned(),
        },
    )
    .expect_err("ambiguous add must fail");
    assert!(matches!(error, ServiceError::Domain(_)));
    let error = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 1,
                replacement: b"x".to_vec(),
            }],
        },
    )
    .expect_err("ambiguous direct edit must fail");
    assert!(matches!(error, ServiceError::Domain(_)));
    assert_eq!(fs::read(&path).unwrap(), before);
    for strict in [false, true] {
        let report = TeffService::check_paths(&[&path], strict).expect("check ambiguous");
        assert_eq!(report.code, 1);
    }
}

#[test]
fn quarantined_body_span_rejects_overlap_and_allows_unrelated() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("orphan.md");
    fs::write(&path, ORPHAN).unwrap();
    let view = TeffService::open_document(&path).expect("open orphan");
    assert!(!view.valid);
    let span = view.quarantine.spans[0].span.clone();
    let before = fs::read(&path).unwrap();
    let error = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: span.start,
                end: span.end,
                replacement: b"x".to_vec(),
            }],
        },
    )
    .expect_err("quarantined span must be protected");
    assert!(matches!(error, ServiceError::QuarantineOverlap { .. }));
    assert_eq!(fs::read(&path).unwrap(), before);

    let view = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 1,
                replacement: b"!".to_vec(),
            }],
        },
    )
    .expect("unrelated body edit");
    assert!(view.body.starts_with("! Orphan"));
    let after = fs::read(&path).unwrap();
    assert!(contains(&after, &before[span.start..span.end]));
    assert!(!view.valid);
}

#[test]
fn lock_contention_rejects_second_session() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello\n");
    let session = TeffService::open_session(&path).expect("first session");
    let error = TeffService::open_session(&path).expect_err("second session must be locked");
    assert!(matches!(error, ServiceError::Locked { .. }));
    let updated = session
        .add_comment(
            &view.content_token,
            &AddCommentRequest {
                actor: "alice".to_owned(),
                start: 0,
                end: 5,
                text: "locked edit".to_owned(),
            },
        )
        .expect("session mutation");
    assert!(updated.valid);
    drop(session);
    TeffService::open_session(&path).expect("lock released");
}

#[cfg(unix)]
#[test]
fn atomic_write_failure_leaves_original_bytes() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().expect("tempdir");
    let nested = dir.path().join("nested");
    fs::create_dir_all(&nested).unwrap();
    let path = nested.join("doc.md");
    fs::write(&path, b"Hello\n").unwrap();
    let view = TeffService::open_document(&path).expect("open");
    let session = TeffService::open_session(&path).expect("session");
    let before = fs::read(&path).unwrap();
    let mut permissions = fs::metadata(&nested).unwrap().permissions();
    permissions.set_mode(0o555);
    fs::set_permissions(&nested, permissions).unwrap();
    let result = session.add_comment(
        &view.content_token,
        &AddCommentRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 5,
            text: "cannot write".to_owned(),
        },
    );
    let mut restore = fs::metadata(&nested).unwrap().permissions();
    restore.set_mode(0o755);
    fs::set_permissions(&nested, restore).unwrap();
    assert!(
        result.is_err(),
        "read-only directory must fail atomic write"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn ci_checks_single_multi_strict_unreadable_plain_and_order() {
    let dir = TempDir::new().expect("tempdir");
    let (plain_path, _) = write_file(&dir, "plain.md", b"plain markdown\n");
    let (valid_path, view) = write_file(&dir, "valid.md", b"Hello world\n");
    let view = comment(&valid_path, &view.content_token, 0, 5, "Greet");
    let open_view = view;
    let stale_token = open_view.content_token.clone();
    let _ = stale_token;
    let raw_valid = fs::read_to_string(&valid_path).unwrap();
    let stale_raw = raw_valid.replacen("Hello[^teff-", "Howdy[^teff-", 1);
    let stale_path = dir.path().join("stale.md");
    fs::write(&stale_path, stale_raw).unwrap();
    let corrupt_raw = raw_valid.replacen(
        &open_view.discussions[0].root.clone().unwrap(),
        "0000000000000000000000000000000000000000",
        1,
    );
    let corrupt_path = dir.path().join("corrupt.md");
    fs::write(&corrupt_path, corrupt_raw).unwrap();
    let orphan_path = dir.path().join("orphan.md");
    fs::write(&orphan_path, ORPHAN).unwrap();
    let duplicate_path = dir.path().join("duplicate.md");
    fs::write(&duplicate_path, DUPLICATE).unwrap();
    let ambiguous_path = dir.path().join("ambiguous.md");
    fs::write(&ambiguous_path, AMBIGUOUS).unwrap();
    let missing_path = dir.path().join("missing.md");

    let clean = TeffService::check_paths(&[&plain_path], true).expect("plain check");
    assert_eq!(clean.code, 0);
    assert_eq!(clean.files.len(), 1);
    assert!(clean.files[0].valid);

    let open = TeffService::check_paths(&[&valid_path], true).expect("open review check");
    assert_eq!(open.code, 0);
    assert!(
        open.files[0]
            .discussions
            .iter()
            .any(|d| d.thread_status == "open")
    );

    let default_stale = TeffService::check_paths(&[&stale_path], false).expect("stale default");
    assert_eq!(default_stale.code, 0);
    assert!(default_stale.files[0].has_stale);
    assert!(
        default_stale.files[0]
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == "DesynchronizedTarget")
    );
    let strict_stale = TeffService::check_paths(&[&stale_path], true).expect("stale strict");
    assert_eq!(strict_stale.code, 1);

    for path in [
        &corrupt_path,
        &orphan_path,
        &duplicate_path,
        &ambiguous_path,
    ] {
        let report = TeffService::check_paths(&[path], false).expect("invalid check");
        assert_eq!(report.code, 1, "{}", path.display());
        assert!(!report.files[0].diagnostics.is_empty());
    }

    let empty: Vec<PathBuf> = Vec::new();
    let no_inputs = TeffService::check_paths(&empty, false).expect("empty check");
    assert_eq!(no_inputs.code, 2);
    assert!(no_inputs.files.is_empty());

    let mixed_paths = vec![
        invalid_order_path(&dir, "corrupt.md"),
        missing_path.clone(),
        plain_path.clone(),
        stale_path.clone(),
    ];
    let before: Vec<Vec<u8>> = mixed_paths
        .iter()
        .filter_map(|path| fs::read(path).ok())
        .collect();
    let mixed = TeffService::check_paths(&mixed_paths, false).expect("mixed check");
    assert_eq!(mixed.code, 2);
    assert_eq!(mixed.files.len(), 4);
    assert!(mixed.files.iter().any(|file| !file.readable));
    let reversed: Vec<PathBuf> = mixed_paths.iter().rev().cloned().collect();
    let mixed_reversed = TeffService::check_paths(&reversed, false).expect("reversed check");
    assert_eq!(mixed.code, mixed_reversed.code);
    let after: Vec<Vec<u8>> = mixed_paths
        .iter()
        .filter_map(|path| fs::read(path).ok())
        .collect();
    assert_eq!(before, after);

    let unreadable = TeffService::check_paths(&[&missing_path], true).expect("unreadable check");
    assert_eq!(unreadable.code, 2);
    assert!(!unreadable.files[0].readable);
    assert!(
        unreadable.files[0]
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == "ReadError")
    );
}

fn invalid_order_path(dir: &TempDir, name: &str) -> PathBuf {
    dir.path().join(name)
}

fn git(cwd: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run git")
}

fn git_ok(cwd: &Path, args: &[&str]) -> String {
    let output = git(cwd, args);
    assert!(
        output.status.success(),
        "git {:?} failed: {} {}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn init_signed_repo(dir: &TempDir, name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let key = dir.path().join("id_ed25519");
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f", key.to_str().unwrap()])
        .status()
        .expect("ssh-keygen");
    assert!(status.success());
    let public = fs::read_to_string(key.with_extension("pub")).unwrap();
    let allowed = dir.path().join("allowed_signers");
    fs::write(&allowed, format!("teff@example.com {}\n", public.trim())).unwrap();
    let repo = dir.path().join(name);
    fs::create_dir_all(&repo).unwrap();
    git_ok(&repo, &["init", "-q", "-b", "main"]);
    configure_signing(&repo, &key, &allowed);
    (repo, key, allowed)
}

fn init_bare_remote(dir: &TempDir, name: &str) -> PathBuf {
    let remote = dir.path().join(name);
    fs::create_dir_all(&remote).unwrap();
    git_ok(&remote, &["init", "-q", "--bare", "-b", "main"]);
    remote
}

fn clone_signed(dir: &TempDir, remote: &Path, name: &str, key: &Path, allowed: &Path) -> PathBuf {
    let clone = dir.path().join(name);
    git_ok(
        dir.path(),
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    configure_signing(&clone, key, allowed);
    clone
}

fn commit_document(
    repo: &Path,
    relative: &str,
    token: &ContentToken,
    expected_head: Option<String>,
    message: &str,
) -> String {
    TeffService::git_commit_signed(
        repo,
        &GitCommitRequest {
            expected_head,
            message: message.to_owned(),
            documents: vec![DocumentToken {
                path: relative.to_owned(),
                content_token: token.clone(),
            }],
        },
    )
    .expect("guarded commit")
    .commit
}

fn push_main(repo: &Path, head: &str) {
    TeffService::git_push_main(
        repo,
        &GitPushRequest {
            expected_head: head.to_owned(),
            remote: "origin".to_owned(),
        },
    )
    .expect("guarded push");
}

fn commit_parents(repo: &Path, revision: &str) -> Vec<String> {
    git_ok(repo, &["rev-list", "--parents", "-n", "1", revision])
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

fn configure_signing(repo: &Path, key: &Path, allowed: &Path) {
    git_ok(repo, &["config", "user.name", "Teff Test"]);
    git_ok(repo, &["config", "user.email", "teff@example.com"]);
    git_ok(repo, &["config", "gpg.format", "ssh"]);
    git_ok(repo, &["config", "user.signingKey", key.to_str().unwrap()]);
    git_ok(
        repo,
        &[
            "config",
            "gpg.ssh.allowedSignersFile",
            allowed.to_str().unwrap(),
        ],
    );
    git_ok(repo, &["config", "commit.gpgSign", "false"]);
}

#[test]
fn git_status_signed_commit_fetch_merge_push_and_main_guards() {
    let dir = TempDir::new().expect("tempdir");
    let key = dir.path().join("id_ed25519");
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f", key.to_str().unwrap()])
        .status()
        .expect("ssh-keygen");
    assert!(status.success());
    let public = fs::read_to_string(key.with_extension("pub")).unwrap();
    let allowed = dir.path().join("allowed_signers");
    fs::write(&allowed, format!("teff@example.com {}\n", public.trim())).unwrap();

    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    git_ok(&repo, &["init", "-q", "-b", "main"]);
    configure_signing(&repo, &key, &allowed);
    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(repo.join("docs/a.md"), b"Hello\n").unwrap();
    let view = TeffService::open_document(repo.join("docs/a.md")).expect("open");
    let view = comment(&repo.join("docs/a.md"), &view.content_token, 0, 5, "Greet");
    assert!(view.valid);
    let commit = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: None,
            message: "initial review".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/a.md".to_owned(),
                content_token: view.content_token.clone(),
            }],
        },
    )
    .expect("signed commit");
    assert_eq!(commit.branch, "main");
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), commit.commit);
    let verify = git(&repo, &["verify-commit", "HEAD"]);
    assert!(
        verify.status.success(),
        "signed commit must verify: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    let status_view = TeffService::git_status(&repo).expect("status");
    assert!(status_view.on_main);
    assert!(status_view.clean);

    let remote = dir.path().join("origin.git");
    fs::create_dir_all(&remote).unwrap();
    git_ok(&remote, &["init", "-q", "--bare", "-b", "main"]);
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    let push = TeffService::git_push_main(
        &repo,
        &GitPushRequest {
            expected_head: commit.commit.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect("push");
    assert!(!push.summary.is_empty());
    assert_eq!(
        git_ok(&remote, &["rev-parse", "main"]).trim(),
        commit.commit
    );

    let clone = dir.path().join("clone");
    git_ok(
        dir.path(),
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    configure_signing(&clone, &key, &allowed);
    let clone_initial_head = git_ok(&clone, &["rev-parse", "HEAD"]).trim().to_owned();
    fs::create_dir_all(clone.join("docs")).unwrap();
    fs::write(clone.join("docs/b.md"), b"World\n").unwrap();
    let clone_view = TeffService::open_document(clone.join("docs/b.md")).expect("open clone");
    let clone_view = comment(
        &clone.join("docs/b.md"),
        &clone_view.content_token,
        0,
        5,
        "Clone note",
    );
    assert!(clone_view.valid);
    let clone_commit = TeffService::git_commit_signed(
        &clone,
        &GitCommitRequest {
            expected_head: Some(clone_initial_head),
            message: "clone review".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/b.md".to_owned(),
                content_token: clone_view.content_token.clone(),
            }],
        },
    )
    .expect("clone commit");
    TeffService::git_push_main(
        &clone,
        &GitPushRequest {
            expected_head: clone_commit.commit.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect("clone push");
    let merge = TeffService::git_fetch_merge_main(
        &repo,
        &GitFetchMergeRequest {
            expected_head: commit.commit.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect("fetch merge");
    assert!(matches!(merge.outcome.as_str(), "fast_forward" | "merged"));
    assert_eq!(merge.commit.as_deref(), Some(clone_commit.commit.as_str()));
    let status_view = TeffService::git_status(&repo).expect("status after merge");
    assert!(status_view.on_main);
    assert!(status_view.clean);

    git_ok(&repo, &["checkout", "-q", "-b", "feature"]);
    fs::write(repo.join("docs/c.md"), b"Other\n").unwrap();
    let feature_token = ContentToken::from_bytes(&fs::read(repo.join("docs/c.md")).unwrap());
    let head = clone_commit.commit.clone();
    let error = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(head.clone()),
            message: "not main".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/c.md".to_owned(),
                content_token: feature_token,
            }],
        },
    )
    .expect_err("non-main branch must refuse commit");
    assert_eq!(error.code(), "git_error");
    let push_error = TeffService::git_push_main(
        &repo,
        &GitPushRequest {
            expected_head: head.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect_err("non-main branch must refuse push");
    assert_eq!(push_error.code(), "git_error");
    let merge_error = TeffService::git_fetch_merge_main(
        &repo,
        &GitFetchMergeRequest {
            expected_head: head,
            remote: "origin".to_owned(),
        },
    )
    .expect_err("non-main branch must refuse merge");
    assert_eq!(merge_error.code(), "git_error");

    let bad_path = repo.join("docs/bad.md");
    fs::write(&bad_path, AMBIGUOUS).unwrap();
    git_ok(&repo, &["checkout", "-q", "main"]);
    let before_head = git_ok(&repo, &["rev-parse", "HEAD"]);
    let bad_commit = clone_commit.commit.clone();
    let bad_token = ContentToken::from_bytes(AMBIGUOUS);
    let error = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(bad_commit),
            message: "invalid metadata".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/bad.md".to_owned(),
                content_token: bad_token,
            }],
        },
    )
    .expect_err("invalid metadata must not commit");
    assert_eq!(error.code(), "validation_error");
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]), before_head);
}

#[test]
fn git_requests_refuse_stale_head_stale_document_and_dirty_merge() {
    let dir = TempDir::new().expect("tempdir");
    let key = dir.path().join("id_ed25519");
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f", key.to_str().unwrap()])
        .status()
        .expect("ssh-keygen");
    assert!(status.success());
    let public = fs::read_to_string(key.with_extension("pub")).unwrap();
    let allowed = dir.path().join("allowed_signers");
    fs::write(&allowed, format!("teff@example.com {}\n", public.trim())).unwrap();

    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    git_ok(&repo, &["init", "-q", "-b", "main"]);
    configure_signing(&repo, &key, &allowed);
    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(repo.join("docs/a.md"), b"Hello\n").unwrap();
    let view = TeffService::open_document(repo.join("docs/a.md")).expect("open");
    let view = comment(&repo.join("docs/a.md"), &view.content_token, 0, 5, "Greet");
    let commit = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: None,
            message: "initial".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/a.md".to_owned(),
                content_token: view.content_token.clone(),
            }],
        },
    )
    .expect("guarded initial commit");
    let head = commit.commit.clone();

    let remote = dir.path().join("origin.git");
    fs::create_dir_all(&remote).unwrap();
    git_ok(&remote, &["init", "-q", "--bare", "-b", "main"]);
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    TeffService::git_push_main(
        &repo,
        &GitPushRequest {
            expected_head: head.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect("guarded push");
    assert_eq!(git_ok(&remote, &["rev-parse", "main"]).trim(), head);

    let wrong = "0000000000000000000000000000000000000000".to_owned();
    let stale_head = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(wrong.clone()),
            message: "stale head".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/a.md".to_owned(),
                content_token: view.content_token.clone(),
            }],
        },
    )
    .expect_err("stale HEAD must refuse commit");
    assert!(matches!(stale_head, ServiceError::StaleHead { .. }));
    assert_eq!(stale_head.code(), "stale_head");
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), head);
    assert!(git_ok(&repo, &["status", "--porcelain"]).trim().is_empty());

    let stale_document = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(head.clone()),
            message: "stale document".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/a.md".to_owned(),
                content_token: ContentToken::from_bytes(b"stale token"),
            }],
        },
    )
    .expect_err("stale document token must refuse commit");
    assert!(matches!(stale_document, ServiceError::StaleDocument { .. }));
    assert_eq!(stale_document.code(), "stale_document");
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), head);
    assert!(git_ok(&repo, &["status", "--porcelain"]).trim().is_empty());

    let stale_push = TeffService::git_push_main(
        &repo,
        &GitPushRequest {
            expected_head: wrong.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect_err("stale HEAD must refuse push");
    assert!(matches!(stale_push, ServiceError::StaleHead { .. }));
    assert_eq!(stale_push.code(), "stale_head");

    let stale_merge = TeffService::git_fetch_merge_main(
        &repo,
        &GitFetchMergeRequest {
            expected_head: wrong,
            remote: "origin".to_owned(),
        },
    )
    .expect_err("stale HEAD must refuse merge");
    assert!(matches!(stale_merge, ServiceError::StaleHead { .. }));
    assert_eq!(stale_merge.code(), "stale_head");

    fs::write(repo.join("dirty.txt"), b"uncommitted\n").unwrap();
    let dirty_merge = TeffService::git_fetch_merge_main(
        &repo,
        &GitFetchMergeRequest {
            expected_head: head.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect_err("dirty worktree must refuse merge");
    match dirty_merge {
        ServiceError::DirtyWorktree { entries } => {
            assert!(entries.iter().any(|entry| entry.contains("dirty.txt")));
        }
        other => panic!("expected DirtyWorktree, got {other:?}"),
    }
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), head);
}

#[test]
fn reject_and_withdraw_are_recorded_without_application() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let discussion_id = view.discussions[0].id.clone();

    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hi".to_owned(),
            reason: "a".to_owned(),
        },
    )
    .expect("suggest v1");
    let v1 = view.discussions[0].proposals[0].version.id.clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: v1,
            decision: DecisionChoice::Reject,
            seen_versions: Vec::new(),
        },
    )
    .expect("reject v1");
    assert_eq!(view.discussions[0].proposals[0].verdict, "rejected");
    assert!(view.discussions[0].proposals[0].rejected);

    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hey".to_owned(),
            reason: "b".to_owned(),
        },
    )
    .expect("suggest v2");
    let v2 = view.discussions[0]
        .proposals
        .iter()
        .find(|proposal| proposal.verdict == "pending")
        .unwrap()
        .version
        .id
        .clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: v2,
            decision: DecisionChoice::Withdraw,
            seen_versions: Vec::new(),
        },
    )
    .expect("withdraw v2");
    assert!(
        view.discussions[0]
            .proposals
            .iter()
            .any(|proposal| proposal.verdict == "withdrawn")
    );
    let before = fs::read(&path).unwrap();
    let error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest { discussion_id },
    )
    .expect_err("no accepted effect");
    assert!(matches!(error, ServiceError::Domain(_)));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn reload_observes_external_edit_and_token_change() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello\n");
    let session = TeffService::open_session(&path).expect("session");
    fs::write(&path, b"External text\n").expect("external edit");
    let reloaded = session.reload().expect("reload");
    assert_ne!(reloaded.content_token, view.content_token);
    assert_eq!(reloaded.body, "External text\n");
    assert!(reloaded.valid);
}

#[test]
fn apply_accepted_shifts_later_marker_endpoint() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"aa bb cc\n");
    let view = comment(&path, &view.content_token, 0, 2, "first");
    let first = view.discussions[0].id.clone();
    let view = comment(&path, &view.content_token, 6, 8, "second");
    let second = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != first)
        .unwrap()
        .id
        .clone();
    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: first.clone(),
            replacement: "longer".to_owned(),
            reason: "expand".to_owned(),
        },
    )
    .expect("suggest");
    let version = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == first)
        .unwrap()
        .proposals[0]
        .version
        .id
        .clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: first.clone(),
            version_id: version,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept");
    let view = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: first.clone(),
        },
    )
    .expect("apply");
    let first_view = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == first)
        .unwrap();
    let second_view = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == second)
        .unwrap();
    assert_eq!(first_view.anchor.marker_endpoint, 6);
    assert_eq!(second_view.anchor.marker_endpoint, 12);
    assert!(first_view.synced && second_view.synced);
    assert!(view.body.starts_with("longer bb cc\n"));
    assert!(view.valid);
}

#[test]
fn add_suggestion_creates_new_discussion_and_optional_comment() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = TeffService::add_suggestion(
        &path,
        &view.content_token,
        &AddSuggestionRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 5,
            replacement: "Hi".to_owned(),
            reason: "shorter".to_owned(),
            comment: None,
        },
    )
    .expect("new suggestion");
    assert!(view.valid);
    assert_eq!(view.discussions.len(), 1);
    let discussion = &view.discussions[0];
    assert_eq!(discussion.events.len(), 1);
    assert_eq!(discussion.events[0].kind, "propose");
    assert_eq!(discussion.proposals.len(), 1);
    assert_eq!(discussion.proposals[0].verdict, "pending");
    assert_eq!(discussion.proposals[0].version.effect, "Hi");
    assert_eq!(discussion.proposals[0].version.anchor.byte_length, 5);
    assert_eq!(
        discussion.proposals[0].version.occurrence,
        discussion.occurrence
    );
    let json = serde_json::to_value(&view).expect("serialize");
    assert_eq!(json["discussions"][0]["events"][0]["kind"], "propose");
    let first_id = discussion.id.clone();

    let view = TeffService::add_suggestion(
        &path,
        &view.content_token,
        &AddSuggestionRequest {
            actor: "bob".to_owned(),
            start: 6,
            end: 11,
            replacement: "Earth".to_owned(),
            reason: "clarify".to_owned(),
            comment: Some("Please review this wording.".to_owned()),
        },
    )
    .expect("suggestion plus comment");
    assert_eq!(view.discussions.len(), 2);
    let added = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != first_id)
        .unwrap();
    assert_eq!(added.events.len(), 2);
    assert!(added.events.iter().any(|event| event.kind == "comment"));
    assert!(added.events.iter().any(|event| event.kind == "propose"));
    assert_eq!(added.proposals.len(), 1);
    assert_eq!(added.proposals[0].version.effect, "Earth");
    assert!(view.valid);
    let strict = TeffService::check_paths(&[&path], true).expect("strict check");
    assert_eq!(strict.code, 0);
}

#[test]
fn reattach_updates_target_and_preserves_prior_versions() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"alpha beta gamma\n");
    let view = comment(&path, &view.content_token, 0, 5, "Initial comment");
    let discussion_id = view.discussions[0].id.clone();
    let old_occurrence = view.discussions[0].occurrence.clone();
    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "A".to_owned(),
            reason: "shorten alpha".to_owned(),
        },
    )
    .expect("suggest before reattach");
    let old_events = view.discussions[0].events.clone();
    let old_proposal = view.discussions[0].proposals[0].clone();

    let view = TeffService::reattach(
        &path,
        &view.content_token,
        &ReattachRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            start: 11,
            end: 16,
            reason: "target changed to gamma".to_owned(),
        },
    )
    .expect("reattach");
    let discussion = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_ne!(discussion.occurrence, old_occurrence);
    assert_eq!(discussion.anchor.marker_endpoint, 16);
    assert_eq!(discussion.anchor.byte_length, 5);
    assert_eq!(discussion.health, "clean");
    assert!(discussion.synced);
    assert!(view.valid);
    assert_eq!(discussion.proposals.len(), 1);
    assert_eq!(discussion.proposals[0], old_proposal);
    assert_eq!(discussion.events.len(), old_events.len() + 1);
    for old_event in &old_events {
        assert!(discussion.events.contains(old_event));
    }
    let reattach_event = discussion
        .events
        .iter()
        .find(|event| event.kind == "reattach")
        .expect("reattach event");
    assert_eq!(reattach_event.actor.as_deref(), Some("alice"));
    assert_eq!(
        reattach_event.reason.as_deref(),
        Some("target changed to gamma")
    );
    assert!(!discussion.summary.contains('\n'));

    let before = fs::read(&path).unwrap();
    let error = TeffService::reattach(
        &path,
        &view.content_token,
        &ReattachRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            start: 0,
            end: 5,
            reason: "   ".to_owned(),
        },
    )
    .expect_err("reattach requires explicit reason");
    assert!(matches!(error, ServiceError::InvalidInput(_)));
    assert_eq!(fs::read(&path).unwrap(), before);

    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "G".to_owned(),
            reason: "shorten gamma".to_owned(),
        },
    )
    .expect("suggest after reattach");
    let discussion = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_eq!(discussion.proposals.len(), 2);
    let preserved = discussion
        .proposals
        .iter()
        .find(|proposal| proposal.version.id == old_proposal.version.id)
        .expect("old proposal");
    assert_eq!(preserved, &old_proposal);
    let new_proposal = discussion
        .proposals
        .iter()
        .find(|proposal| proposal.version.id != old_proposal.version.id)
        .unwrap();
    assert_eq!(new_proposal.version.occurrence, discussion.occurrence);
    assert_eq!(new_proposal.version.anchor.marker_endpoint, 0);
    assert_eq!(new_proposal.version.anchor.byte_length, 5);
}

#[test]
fn unrelated_insertion_before_selection_preserves_version_and_application() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let discussion_id = view.discussions[0].id.clone();
    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hi".to_owned(),
            reason: "shorter".to_owned(),
        },
    )
    .expect("suggest");
    let before_version = view.discussions[0].proposals[0].version.clone();
    assert_eq!(before_version.anchor.marker_endpoint, 0);

    let view = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 0,
                replacement: b"PREFIX ".to_vec(),
            }],
        },
    )
    .expect("insert before selection");
    let discussion = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_eq!(discussion.anchor.marker_endpoint, 12);
    assert_eq!(discussion.proposals[0].version, before_version);
    assert!(discussion.synced);
    assert!(view.valid);

    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: before_version.id.clone(),
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept original version after unrelated insertion");
    let view = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: discussion_id.clone(),
        },
    )
    .expect("apply to same selected fragment");
    assert!(view.body.starts_with("PREFIX Hi world\n"));
    let discussion = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_eq!(discussion.anchor.marker_endpoint, 9);
    assert!(discussion.synced);
    assert!(view.valid);
}

#[test]
fn stale_suggest_refused_until_explicit_reattach_while_reply_and_resolve_allowed() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let discussion_id = view.discussions[0].id.clone();
    let view = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 5,
                replacement: b"Howdy".to_vec(),
            }],
        },
    )
    .expect("external target change");
    assert_eq!(view.discussions[0].health, "desync");
    let before = fs::read(&path).unwrap();
    let error = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hi".to_owned(),
            reason: "stale".to_owned(),
        },
    )
    .expect_err("stale suggest must be refused");
    assert!(matches!(error, ServiceError::Domain(_)));
    assert_eq!(fs::read(&path).unwrap(), before);

    let view = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            body: "reply while stale".to_owned(),
        },
    )
    .expect("reply allowed on desync");
    assert_eq!(view.discussions[0].health, "desync");
    let view = TeffService::resolve(
        &path,
        &view.content_token,
        &ResolveRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
        },
    )
    .expect("resolve allowed on desync");
    assert_eq!(view.discussions[0].thread_status, "resolved");
    assert_eq!(view.discussions[0].health, "desync");

    let view = TeffService::reattach(
        &path,
        &view.content_token,
        &ReattachRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            start: 0,
            end: 5,
            reason: "reattach to current text".to_owned(),
        },
    )
    .expect("explicit reattach");
    assert_eq!(view.discussions[0].health, "clean");
    assert!(view.discussions[0].synced);
    assert_eq!(view.discussions[0].thread_status, "resolved");
    assert!(view.valid);

    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hi".to_owned(),
            reason: "now valid".to_owned(),
        },
    )
    .expect("suggest after reattach");
    assert_eq!(view.discussions[0].proposals.len(), 1);
    assert_eq!(
        view.discussions[0].proposals[0].version.anchor.byte_length,
        5
    );
}

#[test]
fn semantic_merge_clean_creates_signed_two_parent_commit() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(repo.join("docs/doc.md"), b"alpha beta\n").unwrap();
    let doc_path = repo.join("docs/doc.md");
    let view = TeffService::open_document(&doc_path).unwrap();
    let view = comment(&doc_path, &view.content_token, 0, 5, "first note");
    let first_id = view
        .discussions
        .iter()
        .find(|discussion| discussion.anchor.marker_endpoint == 5)
        .unwrap()
        .id
        .clone();
    let view = comment(&doc_path, &view.content_token, 6, 10, "second note");
    let second_id = view
        .discussions
        .iter()
        .find(|discussion| discussion.anchor.marker_endpoint == 10)
        .unwrap()
        .id
        .clone();
    let base_token = view.content_token;
    let base_commit = commit_document(&repo, "docs/doc.md", &base_token, None, "base");
    push_main(&repo, &base_commit);

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let theirs_path = clone.join("docs/doc.md");
    let theirs_view = TeffService::open_document(&theirs_path).unwrap();
    assert_eq!(theirs_view.content_token, base_token);

    let ours_view = TeffService::reply(
        &doc_path,
        &base_token,
        &ReplyRequest {
            actor: "ours".to_owned(),
            discussion_id: first_id,
            body: "ours reply".to_owned(),
        },
    )
    .expect("ours reply");
    let ours_token = ours_view.content_token.clone();
    let ours_commit = commit_document(
        &repo,
        "docs/doc.md",
        &ours_token,
        Some(base_commit.clone()),
        "ours reply",
    );

    let theirs_view = TeffService::reply(
        &theirs_path,
        &base_token,
        &ReplyRequest {
            actor: "theirs".to_owned(),
            discussion_id: second_id,
            body: "theirs reply".to_owned(),
        },
    )
    .expect("theirs reply");
    let theirs_commit = commit_document(
        &clone,
        "docs/doc.md",
        &theirs_view.content_token,
        Some(base_commit),
        "theirs reply",
    );
    push_main(&clone, &theirs_commit);

    let merged = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: ours_commit.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: ours_token,
            }],
        },
    )
    .expect("clean semantic merge");
    assert_eq!(merged.status, "clean");
    let merge_commit = merged.merge_commit.clone().expect("merge commit");
    assert_eq!(
        merged.parents,
        vec![ours_commit.clone(), theirs_commit.clone()]
    );
    assert_eq!(merged.documents[0].status, "clean");
    assert_eq!(
        fs::read(&doc_path).unwrap(),
        merged.documents[0].merged.clone().unwrap()
    );
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        merge_commit.as_str()
    );
    assert_eq!(
        commit_parents(&repo, &merge_commit),
        vec![ours_commit, theirs_commit]
    );
    assert!(git(&repo, &["verify-commit", "HEAD"]).status.success());
    assert!(TeffService::git_status(&repo).unwrap().clean);

    let merged_view = TeffService::open_document(&doc_path).unwrap();
    let texts: Vec<&str> = merged_view
        .discussions
        .iter()
        .flat_map(|discussion| discussion.events.iter())
        .filter_map(|event| event.text.as_deref())
        .collect();
    assert!(texts.contains(&"ours reply"));
    assert!(texts.contains(&"theirs reply"));
}

#[test]
fn semantic_merge_reports_body_conflict_and_resolves_explicitly() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(repo.join("docs/doc.md"), b"base line\nsecond\n").unwrap();
    let doc_path = repo.join("docs/doc.md");
    let view = TeffService::open_document(&doc_path).unwrap();
    let view = comment(&doc_path, &view.content_token, 0, 4, "base note");
    let base_token = view.content_token;
    let base_commit = commit_document(&repo, "docs/doc.md", &base_token, None, "base");
    push_main(&repo, &base_commit);

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let theirs_path = clone.join("docs/doc.md");
    let theirs_view = TeffService::open_document(&theirs_path).unwrap();
    let theirs_view = TeffService::direct_edit(
        &theirs_path,
        &theirs_view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 4,
                replacement: b"theirs".to_vec(),
            }],
        },
    )
    .expect("theirs edit");
    let theirs_commit = commit_document(
        &clone,
        "docs/doc.md",
        &theirs_view.content_token,
        Some(base_commit.clone()),
        "theirs edit",
    );
    push_main(&clone, &theirs_commit);

    let ours_view = TeffService::open_document(&doc_path).unwrap();
    let ours_view = TeffService::direct_edit(
        &doc_path,
        &ours_view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 4,
                replacement: b"ours".to_vec(),
            }],
        },
    )
    .expect("ours edit");
    let ours_token = ours_view.content_token.clone();
    let ours_commit = commit_document(
        &repo,
        "docs/doc.md",
        &ours_token,
        Some(base_commit),
        "ours edit",
    );

    let request = SemanticMergeRequest {
        expected_head: ours_commit.clone(),
        remote: "origin".to_owned(),
        documents: vec![DocumentToken {
            path: "docs/doc.md".to_owned(),
            content_token: ours_token.clone(),
        }],
    };
    let merged = TeffService::semantic_merge(&repo, &request).expect("conflict report");
    assert_eq!(merged.status, "conflicts");
    assert!(merged.merge_commit.is_none());
    serde_json::to_value(&merged).expect("serializable conflict report");
    let report = merged.conflict_report.clone().expect("conflict report");
    assert_eq!(report.documents.len(), 1);
    assert!(!report.documents[0].body.is_empty());
    assert_ne!(
        git(&repo, &["rev-parse", "--verify", "MERGE_HEAD"])
            .status
            .code(),
        Some(0)
    );
    assert!(TeffService::git_status(&repo).unwrap().clean);

    let mut plans = BTreeMap::new();
    plans.insert("docs/doc.md".to_owned(), SemanticConflictPlan::default());
    let stale_remote_head = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: "0000000000000000000000000000000000000000".to_owned(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: ours_token.clone(),
            }],
            plans: plans.clone(),
        },
    )
    .expect_err("stale remote head must be rejected");
    assert!(matches!(
        stale_remote_head,
        ServiceError::StaleRemoteHead { .. }
    ));
    assert_eq!(stale_remote_head.code(), "stale_remote_head");
    let incomplete = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: ours_token.clone(),
            }],
            plans: plans.clone(),
        },
    )
    .expect_err("unresolved conflict choices must be rejected");
    assert_eq!(incomplete.code(), "invalid_conflict_plan");
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        ours_commit.as_str()
    );

    let mut plan = SemanticConflictPlan::default();
    for index in 0..report.documents[0].body.len() {
        plan.body.push(BodyConflictResolution {
            index,
            choice: MergeBodyChoice::Ours,
        });
    }
    for conflict in &report.documents[0].definitions {
        plan.discussions.push(DiscussionConflictResolution {
            discussion_id: conflict.discussion_id.clone(),
            choice: MergeDiscussionChoice::Ours,
        });
    }
    plans.insert("docs/doc.md".to_owned(), plan);
    let resolved = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: ours_token,
            }],
            plans,
        },
    )
    .expect("explicit resolution");
    assert_eq!(resolved.status, "clean");
    let merge_commit = resolved.merge_commit.clone().expect("merge commit");
    assert_eq!(
        resolved.parents,
        vec![ours_commit.clone(), theirs_commit.clone()]
    );
    let resolved_view = TeffService::open_document(&doc_path).unwrap();
    assert!(resolved_view.body.starts_with("ours line\nsecond\n"));
    assert_eq!(
        commit_parents(&repo, &merge_commit),
        vec![ours_commit, theirs_commit]
    );
    assert!(git(&repo, &["verify-commit", "HEAD"]).status.success());
    assert!(TeffService::git_status(&repo).unwrap().clean);
}

#[test]
fn semantic_merge_resolves_two_conflicting_documents_atomically() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::create_dir_all(repo.join("docs")).unwrap();
    for (name, body) in [("a.md", "alpha base\n"), ("b.md", "beta base\n")] {
        fs::write(repo.join("docs").join(name), body).unwrap();
    }
    let a_path = repo.join("docs/a.md");
    let b_path = repo.join("docs/b.md");
    let a_base = TeffService::open_document(&a_path).unwrap();
    let a_base = comment(&a_path, &a_base.content_token, 0, 5, "a base");
    let b_base = TeffService::open_document(&b_path).unwrap();
    let b_base = comment(&b_path, &b_base.content_token, 0, 4, "b base");
    let base_commit = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: None,
            message: "base".to_owned(),
            documents: vec![
                DocumentToken {
                    path: "docs/a.md".to_owned(),
                    content_token: a_base.content_token.clone(),
                },
                DocumentToken {
                    path: "docs/b.md".to_owned(),
                    content_token: b_base.content_token.clone(),
                },
            ],
        },
    )
    .expect("base commit")
    .commit;
    push_main(&repo, &base_commit);

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let a_theirs_path = clone.join("docs/a.md");
    let b_theirs_path = clone.join("docs/b.md");
    let a_theirs = TeffService::direct_edit(
        &a_theirs_path,
        &TeffService::open_document(&a_theirs_path)
            .unwrap()
            .content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 5,
                replacement: b"theirs-a".to_vec(),
            }],
        },
    )
    .unwrap();
    let b_theirs = TeffService::direct_edit(
        &b_theirs_path,
        &TeffService::open_document(&b_theirs_path)
            .unwrap()
            .content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 4,
                replacement: b"theirs-b".to_vec(),
            }],
        },
    )
    .unwrap();
    let theirs_commit = TeffService::git_commit_signed(
        &clone,
        &GitCommitRequest {
            expected_head: Some(base_commit.clone()),
            message: "theirs".to_owned(),
            documents: vec![
                DocumentToken {
                    path: "docs/a.md".to_owned(),
                    content_token: a_theirs.content_token.clone(),
                },
                DocumentToken {
                    path: "docs/b.md".to_owned(),
                    content_token: b_theirs.content_token.clone(),
                },
            ],
        },
    )
    .expect("theirs commit")
    .commit;
    push_main(&clone, &theirs_commit);

    let a_ours = TeffService::direct_edit(
        &a_path,
        &TeffService::open_document(&a_path).unwrap().content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 5,
                replacement: b"ours-a".to_vec(),
            }],
        },
    )
    .unwrap();
    let b_ours = TeffService::direct_edit(
        &b_path,
        &TeffService::open_document(&b_path).unwrap().content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 4,
                replacement: b"ours-b".to_vec(),
            }],
        },
    )
    .unwrap();
    let ours_token_a = a_ours.content_token.clone();
    let ours_token_b = b_ours.content_token.clone();
    let ours_commit = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(base_commit),
            message: "ours".to_owned(),
            documents: vec![
                DocumentToken {
                    path: "docs/a.md".to_owned(),
                    content_token: ours_token_a.clone(),
                },
                DocumentToken {
                    path: "docs/b.md".to_owned(),
                    content_token: ours_token_b.clone(),
                },
            ],
        },
    )
    .expect("ours commit")
    .commit;

    let merge_request = SemanticMergeRequest {
        expected_head: ours_commit.clone(),
        remote: "origin".to_owned(),
        documents: vec![
            DocumentToken {
                path: "docs/a.md".to_owned(),
                content_token: ours_token_a.clone(),
            },
            DocumentToken {
                path: "docs/b.md".to_owned(),
                content_token: ours_token_b.clone(),
            },
        ],
    };
    let merged = TeffService::semantic_merge(&repo, &merge_request).expect("conflict report");
    assert_eq!(merged.status, "conflicts");
    let report = merged.conflict_report.clone().unwrap();
    assert_eq!(report.documents.len(), 2);
    assert_ne!(
        git(&repo, &["rev-parse", "--verify", "MERGE_HEAD"])
            .status
            .code(),
        Some(0)
    );

    let resolution_documents = merge_request.documents.clone();
    let mut incomplete = BTreeMap::new();
    incomplete.insert("docs/a.md".to_owned(), SemanticConflictPlan::default());
    let missing = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs.clone(),
            remote: "origin".to_owned(),
            documents: resolution_documents.clone(),
            plans: incomplete,
        },
    )
    .expect_err("missing document plan");
    assert_eq!(missing.code(), "invalid_conflict_plan");

    let mut extra = BTreeMap::new();
    extra.insert("docs/a.md".to_owned(), SemanticConflictPlan::default());
    extra.insert("docs/b.md".to_owned(), SemanticConflictPlan::default());
    extra.insert("docs/extra.md".to_owned(), SemanticConflictPlan::default());
    let extra_error = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs.clone(),
            remote: "origin".to_owned(),
            documents: resolution_documents.clone(),
            plans: extra,
        },
    )
    .expect_err("extra document plan");
    assert_eq!(extra_error.code(), "invalid_conflict_plan");

    let mut plans = BTreeMap::new();
    for document in &report.documents {
        let mut plan = SemanticConflictPlan::default();
        for index in 0..document.body.len() {
            plan.body.push(BodyConflictResolution {
                index,
                choice: MergeBodyChoice::Ours,
            });
        }
        for conflict in &document.definitions {
            plan.discussions.push(DiscussionConflictResolution {
                discussion_id: conflict.discussion_id.clone(),
                choice: MergeDiscussionChoice::Ours,
            });
        }
        plans.insert(document.path.clone(), plan);
    }
    let mut partial_plans = plans.clone();
    partial_plans.insert("docs/a.md".to_owned(), SemanticConflictPlan::default());
    let incomplete_choices = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs.clone(),
            remote: "origin".to_owned(),
            documents: resolution_documents.clone(),
            plans: partial_plans,
        },
    )
    .expect_err("incomplete choices");
    assert_eq!(incomplete_choices.code(), "invalid_conflict_plan");
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        ours_commit.as_str()
    );
    assert!(TeffService::git_status(&repo).unwrap().clean);
    assert_ne!(
        git(&repo, &["rev-parse", "--verify", "MERGE_HEAD"])
            .status
            .code(),
        Some(0)
    );

    let resolved = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs,
            remote: "origin".to_owned(),
            documents: resolution_documents,
            plans,
        },
    )
    .expect("atomic multi-document resolution");
    assert_eq!(resolved.status, "clean");
    let merge_commit = resolved.merge_commit.clone().expect("merge commit");
    let parents = vec![ours_commit.clone(), theirs_commit.clone()];
    assert_eq!(resolved.parents, parents);
    assert_eq!(commit_parents(&repo, &merge_commit), parents);
    assert!(fs::read_to_string(&a_path).unwrap().starts_with("ours-a"));
    assert!(fs::read_to_string(&b_path).unwrap().starts_with("ours-b"));
    assert!(git(&repo, &["verify-commit", "HEAD"]).status.success());
    assert!(TeffService::git_status(&repo).unwrap().clean);
}

#[test]
fn semantic_merge_clean_and_conflicting_documents_rolls_back_on_failure() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(repo.join("docs/clean.md"), b"clean base\n").unwrap();
    fs::write(repo.join("docs/conflict.md"), b"conflict base\n").unwrap();
    let clean_path = repo.join("docs/clean.md");
    let conflict_path = repo.join("docs/conflict.md");
    let clean_base = TeffService::open_document(&clean_path).unwrap();
    let conflict_base = TeffService::open_document(&conflict_path).unwrap();
    let base_commit = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: None,
            message: "base".to_owned(),
            documents: vec![
                DocumentToken {
                    path: "docs/clean.md".to_owned(),
                    content_token: clean_base.content_token,
                },
                DocumentToken {
                    path: "docs/conflict.md".to_owned(),
                    content_token: conflict_base.content_token,
                },
            ],
        },
    )
    .expect("base commit")
    .commit;
    push_main(&repo, &base_commit);

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let conflict_theirs_path = clone.join("docs/conflict.md");
    let theirs_view = TeffService::direct_edit(
        &conflict_theirs_path,
        &TeffService::open_document(&conflict_theirs_path)
            .unwrap()
            .content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 14,
                replacement: b"theirs-conflict".to_vec(),
            }],
        },
    )
    .unwrap();
    let theirs_commit = commit_document(
        &clone,
        "docs/conflict.md",
        &theirs_view.content_token,
        Some(base_commit.clone()),
        "theirs conflict",
    );
    push_main(&clone, &theirs_commit);

    let clean_ours = TeffService::direct_edit(
        &clean_path,
        &TeffService::open_document(&clean_path)
            .unwrap()
            .content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 10,
                replacement: b"clean ours".to_vec(),
            }],
        },
    )
    .unwrap();
    let conflict_ours = TeffService::direct_edit(
        &conflict_path,
        &TeffService::open_document(&conflict_path)
            .unwrap()
            .content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 14,
                replacement: b"ours-conflict".to_vec(),
            }],
        },
    )
    .unwrap();
    let clean_token = clean_ours.content_token.clone();
    let conflict_token = conflict_ours.content_token.clone();
    let ours_commit = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(base_commit),
            message: "ours".to_owned(),
            documents: vec![
                DocumentToken {
                    path: "docs/clean.md".to_owned(),
                    content_token: clean_token.clone(),
                },
                DocumentToken {
                    path: "docs/conflict.md".to_owned(),
                    content_token: conflict_token.clone(),
                },
            ],
        },
    )
    .expect("ours commit")
    .commit;

    let request = SemanticMergeRequest {
        expected_head: ours_commit.clone(),
        remote: "origin".to_owned(),
        documents: vec![
            DocumentToken {
                path: "docs/clean.md".to_owned(),
                content_token: clean_token.clone(),
            },
            DocumentToken {
                path: "docs/conflict.md".to_owned(),
                content_token: conflict_token.clone(),
            },
        ],
    };
    let merged = TeffService::semantic_merge(&repo, &request).expect("conflict report");
    assert_eq!(merged.status, "conflicts");
    let report = merged.conflict_report.clone().unwrap();
    assert_eq!(report.documents.len(), 1);
    assert_eq!(report.documents[0].path, "docs/conflict.md");
    assert!(
        merged
            .documents
            .iter()
            .any(|document| document.path == "docs/clean.md" && document.status == "clean")
    );

    let mut plans = BTreeMap::new();
    plans.insert("docs/clean.md".to_owned(), SemanticConflictPlan::default());
    let mut conflict_plan = SemanticConflictPlan::default();
    for index in 0..report.documents[0].body.len() {
        conflict_plan.body.push(BodyConflictResolution {
            index,
            choice: MergeBodyChoice::Ours,
        });
    }
    for conflict in &report.documents[0].definitions {
        conflict_plan
            .discussions
            .push(DiscussionConflictResolution {
                discussion_id: conflict.discussion_id.clone(),
                choice: MergeDiscussionChoice::Ours,
            });
    }
    plans.insert("docs/conflict.md".to_owned(), conflict_plan);

    let mut missing_clean_plan = BTreeMap::new();
    missing_clean_plan.insert(
        "docs/conflict.md".to_owned(),
        plans["docs/conflict.md"].clone(),
    );
    let missing_clean = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs.clone(),
            remote: "origin".to_owned(),
            documents: request.documents.clone(),
            plans: missing_clean_plan,
        },
    )
    .expect_err("missing clean document plan");
    assert_eq!(missing_clean.code(), "invalid_conflict_plan");

    let clean_before = fs::read(&clean_path).unwrap();
    let conflict_before = fs::read(&conflict_path).unwrap();
    git_ok(
        &repo,
        &["config", "user.signingKey", "/nonexistent/teff-key"],
    );
    let failed = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs.clone(),
            remote: "origin".to_owned(),
            documents: request.documents.clone(),
            plans: plans.clone(),
        },
    )
    .expect_err("signing failure must abort the merge");
    assert_eq!(failed.code(), "git_error");
    assert_eq!(fs::read(&clean_path).unwrap(), clean_before);
    assert_eq!(fs::read(&conflict_path).unwrap(), conflict_before);
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        ours_commit.as_str()
    );
    assert!(TeffService::git_status(&repo).unwrap().clean);
    assert_ne!(
        git(&repo, &["rev-parse", "--verify", "MERGE_HEAD"])
            .status
            .code(),
        Some(0)
    );

    configure_signing(&repo, &key, &allowed);
    let resolved = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs,
            remote: "origin".to_owned(),
            documents: request.documents,
            plans,
        },
    )
    .expect("resolution after restoring signing");
    assert_eq!(resolved.status, "clean");
    let merge_commit = resolved.merge_commit.clone().expect("merge commit");
    let parents = vec![ours_commit.clone(), theirs_commit.clone()];
    assert_eq!(resolved.parents, parents);
    assert_eq!(commit_parents(&repo, &merge_commit), parents);
    assert!(
        fs::read_to_string(&clean_path)
            .unwrap()
            .starts_with("clean ours")
    );
    assert!(
        fs::read_to_string(&conflict_path)
            .unwrap()
            .starts_with("ours-conflict")
    );
    assert!(git(&repo, &["verify-commit", "HEAD"]).status.success());
    assert!(TeffService::git_status(&repo).unwrap().clean);
}

#[test]
fn semantic_merge_fast_forwards_descendant_and_returns_actual_target_bytes() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::create_dir_all(repo.join("docs")).unwrap();
    let doc_path = repo.join("docs/doc.md");
    fs::write(&doc_path, b"base line\n").unwrap();
    let view = TeffService::open_document(&doc_path).unwrap();
    let view = comment(&doc_path, &view.content_token, 0, 4, "base note");
    let base_token = view.content_token.clone();
    let base_commit = commit_document(&repo, "docs/doc.md", &base_token, None, "base");
    push_main(&repo, &base_commit);

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let theirs_path = clone.join("docs/doc.md");
    let theirs_base = TeffService::open_document(&theirs_path).unwrap();
    TeffService::direct_edit(
        &theirs_path,
        &theirs_base.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 4,
                replacement: b"theirs".to_vec(),
            }],
        },
    )
    .expect("theirs edit");
    let canonical_text = String::from_utf8(fs::read(&theirs_path).unwrap()).expect("utf8");
    let drifted_text = canonical_text.replacen("\n\n    <details>", "\n\n\n    <details>", 1);
    assert_ne!(drifted_text, canonical_text);
    let drifted_raw = drifted_text.into_bytes();
    fs::write(&theirs_path, &drifted_raw).unwrap();
    let theirs_token = ContentToken::from_bytes(&drifted_raw);
    let theirs_commit = commit_document(
        &clone,
        "docs/doc.md",
        &theirs_token,
        Some(base_commit.clone()),
        "theirs drift",
    );
    push_main(&clone, &theirs_commit);

    let merged = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: base_commit.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: base_token,
            }],
        },
    )
    .expect("fast-forward semantic merge");
    assert_eq!(merged.status, "fast_forward");
    assert_eq!(merged.ours, base_commit);
    assert_eq!(merged.base, base_commit);
    assert_eq!(merged.theirs, theirs_commit);
    assert_eq!(merged.merge_commit.as_deref(), Some(theirs_commit.as_str()));
    assert_eq!(merged.parents, vec![theirs_commit.clone()]);
    assert_eq!(merged.documents.len(), 1);
    assert_eq!(merged.documents[0].status, "clean");
    assert_eq!(
        merged.documents[0].merged.as_deref(),
        Some(drifted_raw.as_slice())
    );
    assert_eq!(fs::read(&doc_path).unwrap(), drifted_raw);
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        theirs_commit.as_str()
    );
    assert_eq!(commit_parents(&repo, &theirs_commit), vec![base_commit]);
    assert!(TeffService::git_status(&repo).unwrap().clean);
    assert_ne!(
        git(&repo, &["rev-parse", "--verify", "MERGE_HEAD"])
            .status
            .code(),
        Some(0)
    );

    let same = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: theirs_commit.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: ContentToken::from_bytes(&drifted_raw),
            }],
        },
    )
    .expect("up-to-date semantic merge");
    assert_eq!(same.status, "up_to_date");
    assert!(same.merge_commit.is_none());
    assert_eq!(same.parents, vec![theirs_commit.clone()]);
    assert_eq!(
        same.documents[0].merged.as_deref(),
        Some(drifted_raw.as_slice())
    );
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        theirs_commit.as_str()
    );

    let local_view = TeffService::open_document(&doc_path).unwrap();
    TeffService::direct_edit(
        &doc_path,
        &local_view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 6,
                replacement: b"local".to_vec(),
            }],
        },
    )
    .expect("local edit");
    let local_canonical = fs::read_to_string(&doc_path).unwrap();
    let local_text = if local_canonical.contains("\n\n\n    <details>") {
        local_canonical
    } else {
        let drifted = local_canonical.replacen("\n\n    <details>", "\n\n\n    <details>", 1);
        assert_ne!(drifted, local_canonical);
        drifted
    };
    assert!(local_text.contains("\n\n\n    <details>"));
    let local_raw = local_text.into_bytes();
    fs::write(&doc_path, &local_raw).unwrap();
    let local_token = ContentToken::from_bytes(&local_raw);
    let local_commit = commit_document(
        &repo,
        "docs/doc.md",
        &local_token,
        Some(theirs_commit.clone()),
        "local work",
    );
    let behind = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: local_commit.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: local_token,
            }],
        },
    )
    .expect("remote behind semantic merge");
    assert_eq!(behind.status, "up_to_date");
    assert!(behind.merge_commit.is_none());
    assert_eq!(behind.parents, vec![local_commit.clone()]);
    assert_eq!(
        behind.documents[0].merged.as_deref(),
        Some(local_raw.as_slice())
    );
    assert_eq!(fs::read(&doc_path).unwrap(), local_raw);
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        local_commit.as_str()
    );
    assert!(TeffService::git_status(&repo).unwrap().clean);
}

#[test]
fn semantic_merge_refuses_invalid_fast_forward_target_without_movement() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::create_dir_all(repo.join("docs")).unwrap();
    let doc_path = repo.join("docs/doc.md");
    fs::write(&doc_path, b"base line\n").unwrap();
    let base_token = TeffService::open_document(&doc_path).unwrap().content_token;
    let base_commit = commit_document(&repo, "docs/doc.md", &base_token, None, "base");
    push_main(&repo, &base_commit);
    let base_raw = fs::read(&doc_path).unwrap();

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let theirs_path = clone.join("docs/doc.md");
    fs::write(&theirs_path, MALFORMED_XML).unwrap();
    git_ok(&clone, &["add", "--", "docs/doc.md"]);
    git_ok(&clone, &["commit", "-S", "-m", "invalid target"]);
    let theirs_commit = git_ok(&clone, &["rev-parse", "HEAD"]).trim().to_owned();
    push_main(&clone, &theirs_commit);

    let error = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: base_commit.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: base_token,
            }],
        },
    )
    .expect_err("invalid target document must be refused");
    assert_eq!(error.code(), "semantic_merge_error");
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        base_commit.as_str()
    );
    assert_eq!(fs::read(&doc_path).unwrap(), base_raw);
    assert!(TeffService::git_status(&repo).unwrap().clean);
    assert_ne!(
        git(&repo, &["rev-parse", "--verify", "MERGE_HEAD"])
            .status
            .code(),
        Some(0)
    );
}

#[test]
fn semantic_merge_stale_guards_and_invalid_requests() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(repo.join("docs/doc.md"), b"Hello\n").unwrap();
    let doc_path = repo.join("docs/doc.md");
    let view = TeffService::open_document(&doc_path).unwrap();
    let token = view.content_token.clone();
    let head = commit_document(&repo, "docs/doc.md", &token, None, "base");

    let wrong = "0000000000000000000000000000000000000000".to_owned();
    let stale_head = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: wrong,
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: token.clone(),
            }],
        },
    )
    .expect_err("stale head");
    assert!(matches!(stale_head, ServiceError::StaleHead { .. }));

    let stale_document = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: head.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: ContentToken::from_bytes(b"wrong"),
            }],
        },
    )
    .expect_err("stale document");
    assert!(matches!(stale_document, ServiceError::StaleDocument { .. }));

    fs::write(repo.join("dirty.txt"), b"dirty\n").unwrap();
    let dirty = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: head.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: token.clone(),
            }],
        },
    )
    .expect_err("dirty worktree");
    assert!(matches!(dirty, ServiceError::DirtyWorktree { .. }));
    fs::remove_file(repo.join("dirty.txt")).unwrap();

    let empty = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: head.clone(),
            remote: "origin".to_owned(),
            documents: Vec::new(),
        },
    )
    .expect_err("empty documents");
    assert_eq!(empty.code(), "invalid_input");
    let duplicate = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: head,
            remote: "origin".to_owned(),
            documents: vec![
                DocumentToken {
                    path: "docs/doc.md".to_owned(),
                    content_token: token.clone(),
                },
                DocumentToken {
                    path: "docs/doc.md".to_owned(),
                    content_token: token,
                },
            ],
        },
    )
    .expect_err("duplicate documents");
    assert_eq!(duplicate.code(), "invalid_input");
}

#[test]
fn recovery_restore_from_commit_and_post_recovery_commit() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    let doc_path = repo.join("docs/doc.md");
    fs::write(&doc_path, b"base\n").unwrap();
    let view = TeffService::open_document(&doc_path).unwrap();
    let view = comment(&doc_path, &view.content_token, 0, 4, "base note");
    let base_token = view.content_token.clone();
    let base_raw = fs::read(&doc_path).unwrap();
    let base_commit = commit_document(&repo, "docs/doc.md", &base_token, None, "base");

    let v2 = TeffService::direct_edit(
        &doc_path,
        &base_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 4,
                replacement: b"next".to_vec(),
            }],
        },
    )
    .unwrap();
    let v2_commit = commit_document(
        &repo,
        "docs/doc.md",
        &v2.content_token,
        Some(base_commit.clone()),
        "next",
    );

    fs::write(&doc_path, MALFORMED_XML).unwrap();
    let corrupt_token = ContentToken::from_bytes(MALFORMED_XML);
    let recovered = TeffService::recover_document(
        &doc_path,
        &corrupt_token,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "restore last good".to_owned(),
            mode: RecoveryMode::RestoreFromCommit {
                commit: base_commit.clone(),
            },
        },
    )
    .expect("restore from commit");
    let recovered_json = serde_json::to_value(&recovered).expect("serializable recovery view");
    assert_eq!(
        recovered_json["receipt"]["mode"]["mode"],
        "restore_from_commit"
    );
    assert_eq!(recovered.document.content_token, base_token);
    assert_eq!(fs::read(&doc_path).unwrap(), base_raw);
    assert!(recovered.document.valid);
    assert_eq!(recovered.receipt.target, base_commit);
    assert_eq!(recovered.receipt.actor, "alice");
    assert_eq!(recovered.receipt.reason, "restore last good");
    assert_eq!(
        recovered.receipt.mode,
        RecoveryMode::RestoreFromCommit {
            commit: base_commit.clone()
        }
    );
    assert!(recovered.receipt.remaining_quarantine.spans.is_empty());

    let commit = commit_document(
        &repo,
        "docs/doc.md",
        &recovered.document.content_token,
        Some(v2_commit.clone()),
        "restore recovery",
    );
    assert_eq!(commit_parents(&repo, &commit), vec![v2_commit]);
    assert!(git(&repo, &["verify-commit", "HEAD"]).status.success());
    assert!(TeffService::git_status(&repo).unwrap().clean);
}

#[test]
fn recovery_remove_discussion_preserves_unrelated_bytes_and_commits() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    let doc_path = repo.join("docs/doc.md");
    fs::write(&doc_path, b"aa bb cc\n").unwrap();
    let view = TeffService::open_document(&doc_path).unwrap();
    let view = comment(&doc_path, &view.content_token, 0, 2, "first");
    let first_id = view.discussions[0].id.clone();
    let expected_raw = fs::read(&doc_path).unwrap();
    let view = comment(&doc_path, &view.content_token, 6, 8, "second");
    let second = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != first_id)
        .unwrap();
    let second_id = second.id.clone();
    let second_root = second.root.clone().unwrap();
    let base_token = view.content_token.clone();
    let base_commit = commit_document(&repo, "docs/doc.md", &base_token, None, "base");

    let valid_raw = fs::read_to_string(&doc_path).unwrap();
    let corrupt_raw = valid_raw.replace(
        &format!("root=\"{second_root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
    );
    fs::write(&doc_path, &corrupt_raw).unwrap();
    let corrupt_token = ContentToken::from_bytes(corrupt_raw.as_bytes());

    let recovered = TeffService::recover_document(
        &doc_path,
        &corrupt_token,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "remove damaged discussion".to_owned(),
            mode: RecoveryMode::RemoveDiscussion {
                discussion_id: second_id.clone(),
            },
        },
    )
    .expect("remove discussion");
    assert_eq!(fs::read(&doc_path).unwrap(), expected_raw);
    assert!(recovered.document.valid);
    assert_eq!(recovered.document.discussions.len(), 1);
    assert_eq!(recovered.document.discussions[0].id, first_id);
    assert_eq!(recovered.receipt.target, second_id);
    assert!(recovered.receipt.remaining_quarantine.spans.is_empty());
    assert!(matches!(
        recovered.receipt.mode,
        RecoveryMode::RemoveDiscussion { .. }
    ));

    let commit = commit_document(
        &repo,
        "docs/doc.md",
        &recovered.document.content_token,
        Some(base_commit),
        "remove damaged discussion",
    );
    assert!(git(&repo, &["verify-commit", "HEAD"]).status.success());
    assert!(TeffService::git_status(&repo).unwrap().clean);
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        commit.as_str()
    );
}

#[test]
fn recovery_accept_current_bytes_appends_audit_event_and_commits() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    let doc_path = repo.join("docs/doc.md");
    fs::write(&doc_path, b"base tail\n").unwrap();
    let view = TeffService::open_document(&doc_path).unwrap();
    let view = comment(&doc_path, &view.content_token, 0, 4, "base note");
    let target = view
        .discussions
        .iter()
        .find(|discussion| discussion.anchor.marker_endpoint == 4)
        .unwrap();
    let target_id = target.id.clone();
    let target_root = target.root.clone().unwrap();
    let second_id = comment(&doc_path, &view.content_token, 5, 9, "tail note")
        .discussions
        .iter()
        .find(|discussion| discussion.anchor.marker_endpoint == 9)
        .unwrap()
        .id
        .clone();
    let base_token = TeffService::open_document(&doc_path).unwrap().content_token;
    let base_commit = commit_document(&repo, "docs/doc.md", &base_token, None, "base");

    let valid_raw = fs::read_to_string(&doc_path).unwrap();
    let corrupt_raw = valid_raw.replace(
        &format!("root=\"{target_root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
    );
    assert_ne!(valid_raw, corrupt_raw);
    fs::write(&doc_path, &corrupt_raw).unwrap();
    let corrupt_token = ContentToken::from_bytes(corrupt_raw.as_bytes());
    let corrupt_view = TeffService::open_document(&doc_path).unwrap();
    let corrupted_target = corrupt_view
        .discussions
        .iter()
        .find(|discussion| discussion.id == target_id)
        .unwrap();
    let old_start = corrupted_target.definition_span.as_ref().unwrap().start;
    let old_end = corrupted_target.definition_span.as_ref().unwrap().end;

    let recovered = TeffService::recover_document(
        &doc_path,
        &corrupt_token,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "accept canonical fields".to_owned(),
            mode: RecoveryMode::AcceptCurrentBytes {
                discussion_id: target_id.clone(),
            },
        },
    )
    .expect("accept current bytes");
    let raw_after = fs::read(&doc_path).unwrap();
    let recovered_target = recovered
        .document
        .discussions
        .iter()
        .find(|discussion| discussion.id == target_id)
        .unwrap();
    let new_start = recovered_target.definition_span.as_ref().unwrap().start;
    let new_end = recovered_target.definition_span.as_ref().unwrap().end;
    assert_eq!(
        &raw_after[..old_start],
        &corrupt_raw.as_bytes()[..old_start]
    );
    assert_eq!(&raw_after[new_end..], &corrupt_raw.as_bytes()[old_end..]);
    assert_eq!(
        &raw_after[..new_start],
        &corrupt_raw.as_bytes()[..old_start]
    );
    assert!(recovered.document.valid);
    assert!(recovered_target.synced);
    assert!(recovered.receipt.remaining_quarantine.spans.is_empty());
    assert!(
        recovered
            .document
            .discussions
            .iter()
            .any(|discussion| discussion.id == second_id)
    );
    let audit = recovered_target
        .events
        .iter()
        .find(|event| event.kind == "recover")
        .expect("recover audit event");
    assert_eq!(audit.actor.as_deref(), Some("alice"));
    assert_eq!(audit.reason.as_deref(), Some("accept canonical fields"));
    let timestamp = audit
        .attributes
        .iter()
        .find(|attribute| attribute.name == "timestamp")
        .unwrap()
        .value
        .clone();
    assert!(timestamp.ends_with('Z'));
    assert_eq!(timestamp.len(), 20);

    let commit = commit_document(
        &repo,
        "docs/doc.md",
        &recovered.document.content_token,
        Some(base_commit),
        "accept recovery",
    );
    assert!(git(&repo, &["verify-commit", "HEAD"]).status.success());
    assert!(TeffService::git_status(&repo).unwrap().clean);
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        commit.as_str()
    );
}

#[test]
fn recovery_rejects_invalid_requests_stale_tokens_and_malformed_xml() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"base\n");
    let view = comment(&path, &view.content_token, 0, 4, "note");
    let discussion_id = view.discussions[0].id.clone();
    let token = view.content_token.clone();
    let before = fs::read(&path).unwrap();

    let missing_actor = TeffService::recover_document(
        &path,
        &token,
        &RecoveryRequest {
            actor: " ".to_owned(),
            reason: "reason".to_owned(),
            mode: RecoveryMode::RemoveDiscussion {
                discussion_id: discussion_id.clone(),
            },
        },
    )
    .expect_err("missing actor");
    assert_eq!(missing_actor.code(), "invalid_recovery_request");
    let missing_reason = TeffService::recover_document(
        &path,
        &token,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: String::new(),
            mode: RecoveryMode::RemoveDiscussion {
                discussion_id: discussion_id.clone(),
            },
        },
    )
    .expect_err("missing reason");
    assert_eq!(missing_reason.code(), "invalid_recovery_request");
    let stale = TeffService::recover_document(
        &path,
        &ContentToken::from_bytes(b"wrong"),
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "stale".to_owned(),
            mode: RecoveryMode::RemoveDiscussion { discussion_id },
        },
    )
    .expect_err("stale token");
    assert!(matches!(stale, ServiceError::StaleContentToken { .. }));
    assert_eq!(fs::read(&path).unwrap(), before);

    let malformed_path = dir.path().join("malformed.md");
    fs::write(&malformed_path, MALFORMED_XML).unwrap();
    let malformed_token = ContentToken::from_bytes(MALFORMED_XML);
    let malformed_id = "0190a5e0-0000-7000-8000-000000000061";
    let malformed_error = TeffService::recover_document(
        &malformed_path,
        &malformed_token,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "accept malformed".to_owned(),
            mode: RecoveryMode::AcceptCurrentBytes {
                discussion_id: malformed_id.to_owned(),
            },
        },
    )
    .expect_err("malformed XML must be refused");
    assert_eq!(malformed_error.code(), "malformed_xml_recovery");
    assert_eq!(fs::read(&malformed_path).unwrap(), MALFORMED_XML);
    let remove_malformed = TeffService::recover_document(
        &malformed_path,
        &malformed_token,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "remove malformed".to_owned(),
            mode: RecoveryMode::RemoveDiscussion {
                discussion_id: malformed_id.to_owned(),
            },
        },
    )
    .expect_err("malformed XML removal must be refused");
    assert_eq!(remove_malformed.code(), "malformed_xml_recovery");
    assert_eq!(fs::read(&malformed_path).unwrap(), MALFORMED_XML);

    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    let repo_doc = repo.join("docs/doc.md");
    fs::write(&repo_doc, b"base\n").unwrap();
    let base_view = TeffService::open_document(&repo_doc).unwrap();
    let base_commit = commit_document(&repo, "docs/doc.md", &base_view.content_token, None, "base");
    fs::write(&repo_doc, b"changed\n").unwrap();
    let changed_token = ContentToken::from_bytes(b"changed\n");
    let missing_commit = TeffService::recover_document(
        &repo_doc,
        &changed_token,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "bad commit".to_owned(),
            mode: RecoveryMode::RestoreFromCommit {
                commit: "0000000000000000000000000000000000000000".to_owned(),
            },
        },
    )
    .expect_err("missing commit");
    assert_eq!(missing_commit.code(), "invalid_restore_target");
    assert_eq!(fs::read(&repo_doc).unwrap(), b"changed\n");

    fs::write(&repo_doc, MALFORMED_XML).unwrap();
    git_ok(&repo, &["add", "docs/doc.md"]);
    git_ok(&repo, &["commit", "-q", "-m", "invalid document"]);
    let bad_commit = git_ok(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    assert_ne!(bad_commit, base_commit);
    let invalid_restore = TeffService::recover_document(
        &repo_doc,
        &ContentToken::from_bytes(MALFORMED_XML),
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "restore invalid".to_owned(),
            mode: RecoveryMode::RestoreFromCommit { commit: bad_commit },
        },
    )
    .expect_err("invalid restored document");
    assert_eq!(invalid_restore.code(), "invalid_restore_target");
    assert_eq!(fs::read(&repo_doc).unwrap(), MALFORMED_XML);
}
