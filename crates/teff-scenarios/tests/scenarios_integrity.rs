mod common;

use std::fs;

use common::*;
use teff_core::{
    Body, Document as CoreDocument, DomainError, History, RefusalReason, Revision, State,
    UnsettledPolicy, merge_without_common_base,
};
use teff_format::{Anchor, Discussion, EventElement, encode, fragment_sha1, marker_token};
use teff_merge::{DiscussionConflictKind, MergeOutcome, merge_with};
use teff_service::{
    AddCommentRequest, ApplyAcceptedRequest, ContentToken, DecideRequest, DecisionChoice,
    DirectEditRequest, DocumentToken, GitCommitRequest, GitFetchMergeRequest, GitPushRequest,
    RecoveryMode, RecoveryRequest, ReplyRequest, ServiceError, TeffService,
};
use tempfile::tempdir;

const D1: &str = "0190a5e0-0000-7000-8000-0000000000a1";
const O1: &str = "0190a5e0-0000-7000-8000-0000000000c1";
const E0: &str = "0190a5e0-0000-7000-8000-0000000000e1";
const E1: &str = "0190a5e0-0000-7000-8000-0000000000e2";

fn corrupt_root(path: &std::path::Path, root: &str) -> Vec<u8> {
    let raw = fs::read_to_string(path).expect("read UTF-8 document");
    let corrupted = raw.replacen(
        &format!("root=\"{root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
        1,
    );
    assert_ne!(corrupted, raw);
    fs::write(path, corrupted.as_bytes()).expect("write corrupt document");
    corrupted.into_bytes()
}

fn remove_raw_spans(raw: &[u8], spans: &[(usize, usize)]) -> Vec<u8> {
    let mut ordered = spans.to_vec();
    ordered.sort_by_key(|(start, _)| *start);
    let mut output = Vec::with_capacity(raw.len());
    let mut cursor = 0usize;
    for (start, end) in ordered {
        if start > cursor && start <= raw.len() {
            output.extend_from_slice(&raw[cursor..start]);
        }
        cursor = cursor.max(end.min(raw.len()));
    }
    if cursor < raw.len() {
        output.extend_from_slice(&raw[cursor..]);
    }
    output
}

fn assert_corrupt_target(error: ServiceError, expected: &str) {
    match error {
        ServiceError::Domain(DomainError::Refused(RefusalReason::CorruptTarget { discussion })) => {
            assert_eq!(discussion.to_string(), expected);
        }
        ServiceError::QuarantineOverlap { .. } => {}
        other => panic!("expected corrupt-target refusal, got {other:?}"),
    }
}

#[test]
fn a15_external_target_edit_desyncs_without_corrupting_metadata() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    let (path, view) = write_repo_doc(&repo, "docs/doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let id = view.discussions[0].id.clone();
    let view = suggest(&path, &view.content_token, &id, "Hi", "shorter");
    let version = view.discussions[0].proposals[0].version.id.clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: id.clone(),
            version_id: version,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept");
    let base_commit = commit_document(&repo, "docs/doc.md", &view.content_token, None, "base");
    let raw_before = fs::read(&path).unwrap();
    let definition_before = definition_segment(&raw_before, &id);

    let text = String::from_utf8(raw_before.clone()).unwrap();
    let edited = text.replacen("Hello", "Howdy", 1);
    fs::write(&path, edited.as_bytes()).unwrap();
    let view = TeffService::open_document(&path).unwrap();
    assert!(view.valid);
    assert!(view.has_stale);
    let discussion = &view.discussions[0];
    assert_eq!(discussion.health, "desync");
    assert!(!discussion.synced);
    let raw_after_edit = fs::read(&path).unwrap();
    assert_eq!(definition_segment(&raw_after_edit, &id), definition_before);

    let apply_error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: id.clone(),
        },
    )
    .expect_err("desync apply must refuse");
    assert!(matches!(
        apply_error,
        ServiceError::Domain(DomainError::Refused(
            RefusalReason::DesynchronizedTarget { .. }
        ))
    ));
    assert_eq!(fs::read(&path).unwrap(), raw_after_edit);

    let commit = commit_document(
        &repo,
        "docs/doc.md",
        &view.content_token,
        Some(base_commit),
        "external target edit remains commit-eligible",
    );
    assert_commit_signed(&repo, &commit);

    let default = TeffService::check_paths(&[&path], false).unwrap();
    assert_eq!(default.code, 0);
    assert!(default.files[0].has_stale);
    assert!(
        default.files[0]
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == "DesynchronizedTarget")
    );
    let strict = TeffService::check_paths(&[&path], true).unwrap();
    assert_eq!(strict.code, 1);
    assert_eq!(fs::read(&path).unwrap(), raw_after_edit);
}

#[test]
fn a16_corrupt_discussion_is_quarantined_while_unrelated_edits_succeed() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    let (path, view) = write_repo_doc(&repo, "docs/doc.md", b"aa bb cc\n");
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
    let view = suggest(&path, &view.content_token, &bad_id, "Z", "replace");
    let version = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == bad_id)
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
            discussion_id: bad_id.clone(),
            version_id: version,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept bad suggestion");
    let base_commit = commit_document(&repo, "docs/doc.md", &view.content_token, None, "base");
    let bad_root = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == bad_id)
        .unwrap()
        .root
        .clone()
        .unwrap();
    let corrupted = corrupt_root(&path, &bad_root);
    let bad_segment = definition_segment(&corrupted, &bad_id);

    let view = TeffService::open_document(&path).unwrap();
    assert!(!view.valid);
    assert!(view.quarantine.commit_blocked);
    assert!(
        view.discussions
            .iter()
            .any(|discussion| discussion.id == bad_id && discussion.health == "bad")
    );
    let before = fs::read(&path).unwrap();

    let reply_error = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "alice".to_owned(),
            discussion_id: bad_id.clone(),
            body: "cannot write corrupt".to_owned(),
        },
    )
    .expect_err("corrupt target reply refused");
    assert_corrupt_target(reply_error, &bad_id);
    assert_eq!(fs::read(&path).unwrap(), before);

    let apply_error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: bad_id.clone(),
        },
    )
    .expect_err("corrupt target apply refused");
    assert_corrupt_target(apply_error, &bad_id);
    assert_eq!(fs::read(&path).unwrap(), before);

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
    let after_reply = fs::read(&path).unwrap();
    assert!(contains_subslice(&after_reply, &bad_segment));
    assert!(
        view.discussions
            .iter()
            .any(|discussion| discussion.id == bad_id && discussion.health == "bad")
    );

    let view = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![teff_service::BodyEdit {
                start: 0,
                end: 0,
                replacement: b"Z".to_vec(),
            }],
        },
    )
    .expect("unrelated direct edit succeeds");
    assert!(view.body.starts_with("Zaa bb cc\n"));
    let after_edit = fs::read(&path).unwrap();
    assert!(contains_subslice(&after_edit, &bad_segment));
    for strict in [false, true] {
        assert_eq!(TeffService::check_paths(&[&path], strict).unwrap().code, 1);
    }

    let commit_error = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(base_commit.clone()),
            message: "corrupt must not commit".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: view.content_token.clone(),
            }],
        },
    )
    .expect_err("corrupt document must not commit");
    assert_eq!(commit_error.code(), "validation_error");
    assert_eq!(head(&repo), base_commit);
    assert_eq!(fs::read(&path).unwrap(), after_edit);
}

#[test]
fn a17_ambiguous_boundaries_are_read_only_and_fail_checks() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    let (path, view) = write_repo_doc(&repo, "docs/ambiguous.md", AMBIGUOUS);
    assert!(view.ambiguous);
    assert!(!view.valid);
    assert!(
        view.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == "AmbiguousBoundary")
    );
    let before = fs::read(&path).unwrap();

    let add_error = TeffService::add_comment(
        &path,
        &view.content_token,
        &AddCommentRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 1,
            text: "blocked".to_owned(),
        },
    )
    .expect_err("ambiguous add refused");
    assert!(matches!(
        add_error,
        ServiceError::Domain(DomainError::Refused(RefusalReason::AmbiguousDocument))
    ));
    let edit_error = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![teff_service::BodyEdit {
                start: 0,
                end: 1,
                replacement: b"x".to_vec(),
            }],
        },
    )
    .expect_err("ambiguous direct edit refused");
    assert!(matches!(
        edit_error,
        ServiceError::Domain(DomainError::Refused(RefusalReason::AmbiguousDocument))
    ));
    assert_eq!(fs::read(&path).unwrap(), before);

    let commit_error = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: None,
            message: "ambiguous must not commit".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/ambiguous.md".to_owned(),
                content_token: view.content_token.clone(),
            }],
        },
    )
    .expect_err("ambiguous commit refused");
    assert_eq!(commit_error.code(), "validation_error");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(
        git_ok(&repo, &["diff", "--cached", "--name-only"])
            .trim()
            .is_empty()
    );

    for strict in [false, true] {
        let report = TeffService::check_paths(&[&path], strict).unwrap();
        assert_eq!(report.code, 1);
        assert!(
            report.files[0]
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.kind == "AmbiguousBoundary")
        );
    }
    let inspected = TeffService::open_document(&path).unwrap();
    assert!(inspected.ambiguous);
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn a18_commit_at_expected_revision_and_signed_verification() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    let (path, view) = write_repo_doc(&repo, "docs/doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let id = view.discussions[0].id.clone();
    let commit1 = commit_document(&repo, "docs/doc.md", &view.content_token, None, "first");
    assert_commit_signed(&repo, &commit1);
    assert_eq!(head(&repo), commit1);
    assert!(TeffService::git_status(&repo).unwrap().clean);

    let view = TeffService::open_document(&path).unwrap();
    let stale_token = view.content_token.clone();
    let view = TeffService::reply(
        &path,
        &stale_token,
        &ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id: id.clone(),
            body: "second revision".to_owned(),
        },
    )
    .unwrap();
    let commit2 = commit_document(
        &repo,
        "docs/doc.md",
        &view.content_token,
        Some(commit1.clone()),
        "second",
    );
    assert_ne!(commit2, commit1);
    assert_commit_signed(&repo, &commit2);
    assert_eq!(head(&repo), commit2);

    let stale = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(commit2.clone()),
            message: "stale".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: stale_token,
            }],
        },
    )
    .expect_err("stale copy refused");
    assert!(matches!(stale, ServiceError::StaleDocument { .. }));
    assert_eq!(head(&repo), commit2);

    let view = TeffService::open_document(&path).unwrap();
    let root = view.discussions[0].root.clone().unwrap();
    let corrupted = corrupt_root(&path, &root);
    let corrupt_token = ContentToken::from_bytes(&corrupted);
    let corrupt_error = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(commit2.clone()),
            message: "corrupt".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: corrupt_token,
            }],
        },
    )
    .expect_err("corrupt metadata refused");
    assert_eq!(corrupt_error.code(), "validation_error");
    assert_eq!(head(&repo), commit2);
    assert_eq!(fs::read(&path).unwrap(), corrupted);

    let (ambiguous_path, ambiguous_view) = write_repo_doc(&repo, "docs/ambiguous.md", AMBIGUOUS);
    let ambiguous_before = fs::read(&ambiguous_path).unwrap();
    let ambiguous_error = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(commit2.clone()),
            message: "ambiguous".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/ambiguous.md".to_owned(),
                content_token: ambiguous_view.content_token.clone(),
            }],
        },
    )
    .expect_err("ambiguous metadata refused");
    assert_eq!(ambiguous_error.code(), "validation_error");
    assert_eq!(head(&repo), commit2);
    assert_eq!(fs::read(&ambiguous_path).unwrap(), ambiguous_before);
    assert_commit_signed(&repo, &commit2);
}

#[test]
fn b01_opposed_verdicts_are_refused_as_unsettled_policy() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let id = view.discussions[0].id.clone();
    let view = suggest(&path, &view.content_token, &id, "Hi", "short");
    let version = view.discussions[0].proposals[0].version.id.clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: id.clone(),
            version_id: version.clone(),
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept");
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "bob".to_owned(),
            discussion_id: id.clone(),
            version_id: version.clone(),
            decision: DecisionChoice::Reject,
            seen_versions: Vec::new(),
        },
    )
    .expect("reject");
    assert_eq!(view.discussions[0].proposals[0].verdict, "opposed");
    let before = fs::read(&path).unwrap();
    let error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest { discussion_id: id },
    )
    .expect_err("opposed verdict must refuse");
    match error {
        ServiceError::Domain(DomainError::Unsettled(UnsettledPolicy::OpposedVerdicts {
            version: actual,
        })) => assert_eq!(actual.to_string(), version),
        other => panic!("expected OpposedVerdicts, got {other:?}"),
    }
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn b02_partial_overlap_application_has_typed_refusal() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"aa bb cc\n");
    let view = comment(&path, &view.content_token, 0, 5, "first");
    let first_id = view.discussions[0].id.clone();
    let view = comment(&path, &view.content_token, 3, 8, "second");
    let second_id = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != first_id)
        .unwrap()
        .id
        .clone();
    let view = suggest(&path, &view.content_token, &first_id, "Hi", "short");
    let version = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == first_id)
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
            discussion_id: first_id.clone(),
            version_id: version,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept");
    let before = fs::read(&path).unwrap();
    let error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: first_id,
        },
    )
    .expect_err("partial overlap refused");
    match error {
        ServiceError::Domain(DomainError::Unsettled(
            UnsettledPolicy::PartialOverlapApplication,
        )) => {}
        other => panic!("expected PartialOverlapApplication, got {other:?}"),
    }
    assert_eq!(fs::read(&path).unwrap(), before);
    let second = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == second_id)
        .unwrap();
    assert!(second.root.is_some());
    assert_eq!(second.thread_status, "open");
}

#[test]
fn b03_cleanup_versus_concurrent_reply_is_typed_refusal() {
    let event = |id: &str, kind: &str, text: &str| {
        EventElement::new(
            "teff-event",
            vec![
                ("id".to_owned(), id.to_owned()),
                ("kind".to_owned(), kind.to_owned()),
                ("text".to_owned(), text.to_owned()),
            ],
        )
        .unwrap()
    };
    let discussion = |summary: &str, events: Vec<EventElement>| {
        Discussion::new(
            D1,
            O1,
            summary,
            Anchor::new(0, 9, fragment_sha1(b"Claim one")),
            events,
        )
        .unwrap()
    };
    let body = format!("Claim one{} tail.\n", marker_token(D1));
    let base = encode(
        body.as_bytes(),
        &[discussion(
            "Base summary.",
            vec![event(E0, "comment", "base")],
        )],
    )
    .expect("encode base");
    let ours = b"Claim one tail.\n\n".to_vec();
    let theirs = encode(
        body.as_bytes(),
        &[discussion(
            "Reply summary.",
            vec![
                event(E0, "comment", "base"),
                event(E1, "comment", "concurrent reply"),
            ],
        )],
    )
    .expect("encode theirs");
    let outcome = merge_with(
        &base,
        &ours,
        &theirs,
        |_, _, _, _| Ok("Rendered".to_owned()),
    )
    .expect("merge returns conflict report");
    let MergeOutcome::Conflicts(report) = outcome else {
        panic!("expected cleanup-versus-reply conflict");
    };
    assert_eq!(report.definitions.len(), 1);
    assert_eq!(report.definitions[0].discussion_id, D1);
    assert_eq!(
        report.definitions[0].kind,
        DiscussionConflictKind::CleanupVsReply
    );

    let state = State::new(
        Revision::ZERO,
        CoreDocument::parsed(Body::new(b"x".to_vec()), Vec::new(), true),
    );
    assert!(matches!(
        state.publication_cleanup(),
        Err(DomainError::Unsettled(UnsettledPolicy::CleanupVersusReply))
    ));
}

#[test]
fn b04_merge_without_provenance_is_typed_refusal() {
    let left = History::new();
    let right = History::new();
    let result = merge_without_common_base(&left, &right);
    assert!(matches!(
        result,
        Err(UnsettledPolicy::MissingCommonBaseProvenance)
    ));
}

#[test]
fn b05_signatures_and_whole_pair_deletion_do_not_prove_teff_validity() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    let (path, view) = write_repo_doc(&repo, "docs/doc.md", b"Hello[^note].\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let id = view.discussions[0].id.clone();
    let commit1 = commit_document(&repo, "docs/doc.md", &view.content_token, None, "teff");
    assert_commit_signed(&repo, &commit1);
    let raw = fs::read_to_string(&path).unwrap();
    let root = view.discussions[0].root.clone().unwrap();

    let marker = format!("[^teff-{id}]");
    let header = format!("[^teff-{id}]:");
    let footer = raw.find(&header).expect("definition header");
    let body_with_marker = &raw[..footer];
    let deleted = format!("{}\n", body_with_marker.replacen(&marker, "", 1));
    fs::write(&path, deleted.as_bytes()).unwrap();
    let deleted_view = TeffService::open_document(&path).unwrap();
    assert!(deleted_view.valid);
    assert!(deleted_view.discussions.is_empty());
    for strict in [false, true] {
        assert_eq!(TeffService::check_paths(&[&path], strict).unwrap().code, 0);
    }
    let commit2 = commit_document(
        &repo,
        "docs/doc.md",
        &deleted_view.content_token,
        Some(commit1),
        "delete whole pair",
    );
    assert_commit_signed(&repo, &commit2);

    let corrupted = raw.replacen(
        &format!("root=\"{root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
        1,
    );
    fs::write(&path, corrupted.as_bytes()).unwrap();
    git_ok(&repo, &["add", "docs/doc.md"]);
    git_ok(
        &repo,
        &["commit", "-q", "-S", "-m", "externally signed corrupt"],
    );
    assert_commit_signed(&repo, "HEAD");
    let inspected = TeffService::open_document(&path).unwrap();
    assert!(!inspected.valid);
    assert_eq!(TeffService::check_paths(&[&path], false).unwrap().code, 1);
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 1);
}

#[test]
fn b06_main_only_workflows_refuse_feature_branch() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    let (path, view) = write_repo_doc(&repo, "docs/a.md", b"Hello\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let commit = commit_document(&repo, "docs/a.md", &view.content_token, None, "initial");
    push_main(&repo, &commit);
    assert_eq!(
        git_ok(&remote, &["rev-parse", "main"]).trim(),
        commit.as_str()
    );

    git_ok(&repo, &["checkout", "-q", "-b", "feature"]);
    let (feature_path, feature_view) = write_repo_doc(&repo, "docs/b.md", b"Feature\n");
    assert!(!TeffService::git_status(&repo).unwrap().on_main);
    let commit_error = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(commit.clone()),
            message: "not main".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/b.md".to_owned(),
                content_token: feature_view.content_token.clone(),
            }],
        },
    )
    .expect_err("feature commit refused");
    assert!(matches!(commit_error, ServiceError::Git(_)));
    assert_eq!(commit_error.code(), "git_error");
    let push_error = TeffService::git_push_main(
        &repo,
        &GitPushRequest {
            expected_head: commit.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect_err("feature push refused");
    assert!(matches!(push_error, ServiceError::Git(_)));
    assert_eq!(push_error.code(), "git_error");
    let merge_error = TeffService::git_fetch_merge_main(
        &repo,
        &GitFetchMergeRequest {
            expected_head: commit.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect_err("feature merge refused");
    assert!(matches!(merge_error, ServiceError::Git(_)));
    assert_eq!(merge_error.code(), "git_error");
    assert_eq!(head(&repo), commit);
    assert_eq!(
        git_ok(&remote, &["rev-parse", "main"]).trim(),
        commit.as_str()
    );
    assert!(feature_path.exists());
    assert!(fs::read(feature_path).unwrap().starts_with(b"Feature\n"));
}

#[test]
fn b07_recovery_restore_from_commit_and_post_recovery_commit() {
    let dir = tempdir().expect("tempdir");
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
            edits: vec![teff_service::BodyEdit {
                start: 0,
                end: 4,
                replacement: b"next".to_vec(),
            }],
        },
    )
    .expect("second revision");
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
    assert_commit_signed(&repo, &commit);
    assert!(TeffService::git_status(&repo).unwrap().clean);
    assert_eq!(
        TeffService::check_paths(&[&doc_path], true).unwrap().code,
        0
    );
}

#[test]
fn b07_recovery_remove_discussion_preserves_unrelated_and_commits() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    let doc_path = repo.join("docs/doc.md");
    fs::write(&doc_path, b"aa bb cc\n").unwrap();
    let view = TeffService::open_document(&doc_path).unwrap();
    let view = comment(&doc_path, &view.content_token, 0, 2, "first");
    let first_id = view.discussions[0].id.clone();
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
    let corrupted = TeffService::open_document(&doc_path).unwrap();
    let corrupted_second = corrupted
        .discussions
        .iter()
        .find(|discussion| discussion.id == second_id)
        .unwrap();
    let marker = corrupted_second.marker_span.as_ref().unwrap();
    let definition = corrupted_second.definition_span.as_ref().unwrap();
    let spans = [
        (marker.start, marker.end),
        (definition.start, definition.end),
    ];
    let expected_raw = remove_raw_spans(corrupt_raw.as_bytes(), &spans);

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
    assert_eq!(
        recovered.receipt.mode,
        RecoveryMode::RemoveDiscussion {
            discussion_id: corrupted_second.id.clone()
        }
    );
    assert!(recovered.receipt.remaining_quarantine.spans.is_empty());

    let commit = commit_document(
        &repo,
        "docs/doc.md",
        &recovered.document.content_token,
        Some(base_commit),
        "remove damaged discussion",
    );
    assert_commit_signed(&repo, &commit);
    assert!(TeffService::git_status(&repo).unwrap().clean);
    assert_eq!(head(&repo), commit);
}

#[test]
fn b07_recovery_accept_current_bytes_adds_audit_and_commits() {
    let dir = tempdir().expect("tempdir");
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
    let corrupted = TeffService::open_document(&doc_path).unwrap();
    let corrupted_target = corrupted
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
    assert_eq!(recovered.receipt.target, target_id);
    assert_eq!(
        recovered.receipt.mode,
        RecoveryMode::AcceptCurrentBytes {
            discussion_id: target_id.clone()
        }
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
    assert_commit_signed(&repo, &commit);
    assert!(TeffService::git_status(&repo).unwrap().clean);
    assert_eq!(head(&repo), commit);
}

#[test]
fn b07_recovery_requires_actor_reason_and_explicit_mode() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"base\n");
    let view = comment(&path, &view.content_token, 0, 4, "note");
    let discussion_id = view.discussions[0].id.clone();
    let token = view.content_token.clone();
    let before = fs::read(&path).unwrap();

    for (actor, reason) in [(" ", "why"), ("alice", "   ")] {
        let error = TeffService::recover_document(
            &path,
            &token,
            &RecoveryRequest {
                actor: actor.to_owned(),
                reason: reason.to_owned(),
                mode: RecoveryMode::RemoveDiscussion {
                    discussion_id: discussion_id.clone(),
                },
            },
        )
        .expect_err("missing actor/reason must refuse");
        assert!(matches!(error, ServiceError::InvalidRecoveryRequest(_)));
        assert_eq!(error.code(), "invalid_recovery_request");
    }
    assert_eq!(fs::read(&path).unwrap(), before);

    assert!(
        serde_json::from_str::<RecoveryRequest>(r#"{"actor":"alice","reason":"why"}"#).is_err()
    );
    assert!(
        serde_json::from_str::<RecoveryRequest>(r#"{"actor":"alice","reason":"why","mode":{}}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<RecoveryRequest>(
            r#"{"actor":"alice","reason":"why","mode":{"mode":"default"}}"#
        )
        .is_err()
    );
    let explicit = serde_json::from_str::<RecoveryRequest>(&format!(
        r#"{{"actor":"alice","reason":"why","mode":{{"mode":"remove_discussion","discussion_id":"{discussion_id}"}}}}"#
    ))
    .expect("explicit recovery mode deserializes");
    assert_eq!(
        explicit.mode,
        RecoveryMode::RemoveDiscussion { discussion_id }
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn b07_recovery_refuses_malformed_xml_and_bad_targets() {
    let dir = tempdir().expect("tempdir");
    let malformed_path = dir.path().join("malformed.md");
    fs::write(&malformed_path, MALFORMED_XML).unwrap();
    let malformed_token = ContentToken::from_bytes(MALFORMED_XML);
    let malformed_id = "0190a5e0-0000-7000-8000-000000000061";
    for mode in [
        RecoveryMode::AcceptCurrentBytes {
            discussion_id: malformed_id.to_owned(),
        },
        RecoveryMode::RemoveDiscussion {
            discussion_id: malformed_id.to_owned(),
        },
    ] {
        let error = TeffService::recover_document(
            &malformed_path,
            &malformed_token,
            &RecoveryRequest {
                actor: "alice".to_owned(),
                reason: "malformed xml".to_owned(),
                mode,
            },
        )
        .expect_err("malformed XML recovery must refuse");
        assert!(matches!(error, ServiceError::MalformedXmlRecovery(_)));
        assert_eq!(error.code(), "malformed_xml_recovery");
        assert_eq!(fs::read(&malformed_path).unwrap(), MALFORMED_XML);
    }

    let (path, view) = write_doc(&dir, "valid.md", b"base\n");
    let view = comment(&path, &view.content_token, 0, 4, "note");
    let before = fs::read(&path).unwrap();
    let bad_restore = TeffService::recover_document(
        &path,
        &view.content_token,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "restore outside git".to_owned(),
            mode: RecoveryMode::RestoreFromCommit {
                commit: "0000000000000000000000000000000000000000".to_owned(),
            },
        },
    )
    .expect_err("bad restore target must refuse");
    assert!(matches!(bad_restore, ServiceError::InvalidRestoreTarget(_)));
    assert_eq!(bad_restore.code(), "invalid_restore_target");
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn b07_recovery_atomic_failure_preserves_original_bytes() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().expect("tempdir");
    let nested = dir.path().join("nested");
    fs::create_dir_all(&nested).unwrap();
    let path = nested.join("doc.md");
    fs::write(&path, b"aa bb cc\n").unwrap();
    let view = TeffService::open_document(&path).unwrap();
    let view = comment(&path, &view.content_token, 0, 2, "first");
    let id = view.discussions[0].id.clone();
    let root = view.discussions[0].root.clone().unwrap();
    corrupt_root(&path, &root);
    let before = fs::read(&path).unwrap();
    let corrupted = TeffService::open_document(&path).unwrap();
    let mut permissions = fs::metadata(&nested).unwrap().permissions();
    permissions.set_mode(0o555);
    fs::set_permissions(&nested, permissions).unwrap();
    let error = TeffService::recover_document(
        &path,
        &corrupted.content_token,
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "cannot write".to_owned(),
            mode: RecoveryMode::AcceptCurrentBytes { discussion_id: id },
        },
    )
    .expect_err("read-only directory must fail atomic write");
    let mut restore = fs::metadata(&nested).unwrap().permissions();
    restore.set_mode(0o755);
    fs::set_permissions(&nested, restore).unwrap();
    assert!(matches!(error, ServiceError::AtomicWrite { .. }));
    assert_eq!(error.code(), "atomic_write_error");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 1);
}

#[test]
fn b08_ci_aliases_and_repeated_inputs_preserve_status_aggregation() {
    let dir = tempdir().expect("tempdir");
    let (valid_path, _) = write_doc(&dir, "valid.md", b"plain markdown\n");
    fs::create_dir_all(dir.path().join("sub")).unwrap();
    let alias = dir.path().join("sub/../valid.md");
    let (invalid_path, _) = write_doc(&dir, "invalid.md", ROOT_MISMATCH);
    let missing = dir.path().join("missing.md");
    let paths = vec![
        valid_path.clone(),
        alias.clone(),
        invalid_path.clone(),
        missing.clone(),
        missing.clone(),
    ];
    let before: Vec<Vec<u8>> = [&valid_path, &invalid_path]
        .iter()
        .map(|path| fs::read(path).unwrap())
        .collect();
    for strict in [false, true] {
        let report = TeffService::check_paths(&paths, strict).unwrap();
        assert_eq!(report.code, 2);
        assert_eq!(report.files.len(), 5);
        assert_eq!(report.files[0].status, "ok");
        assert_eq!(report.files[1].status, "ok");
        assert_eq!(report.files[1].path, alias.display().to_string());
        assert_eq!(report.files[2].status, "invalid");
        assert_eq!(report.files[3].status, "unreadable");
        assert_eq!(report.files[4].status, "unreadable");
        assert_eq!(report.files[3].path, report.files[4].path);
        let reversed: Vec<_> = paths.iter().rev().cloned().collect();
        let reversed_report = TeffService::check_paths(&reversed, strict).unwrap();
        assert_eq!(reversed_report.code, report.code);
        assert_eq!(reversed_report.files.len(), report.files.len());
    }
    let after: Vec<Vec<u8>> = [&valid_path, &invalid_path]
        .iter()
        .map(|path| fs::read(path).unwrap())
        .collect();
    assert_eq!(before, after);
}

#[test]
fn b09_ordinary_operations_refused_until_explicit_recovery_commits() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    let path = repo.join("docs/doc.md");
    fs::write(&path, b"aa bb cc\n").unwrap();
    let view = TeffService::open_document(&path).unwrap();
    let view = comment(&path, &view.content_token, 0, 2, "bad target");
    let bad_id = view.discussions[0].id.clone();
    let view = comment(&path, &view.content_token, 6, 8, "clean target");
    let view = suggest(&path, &view.content_token, &bad_id, "Z", "replace");
    let version = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == bad_id)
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
            discussion_id: bad_id.clone(),
            version_id: version,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept bad target suggestion");
    let base_commit = commit_document(&repo, "docs/doc.md", &view.content_token, None, "base");
    let root = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == bad_id)
        .unwrap()
        .root
        .clone()
        .unwrap();
    let corrupted = corrupt_root(&path, &root);
    let corrupted_view = TeffService::open_document(&path).unwrap();
    let before = fs::read(&path).unwrap();

    let reply_error = TeffService::reply(
        &path,
        &corrupted_view.content_token,
        &ReplyRequest {
            actor: "alice".to_owned(),
            discussion_id: bad_id.clone(),
            body: "ordinary edit refused".to_owned(),
        },
    )
    .expect_err("ordinary edit refuses corrupt target");
    assert_corrupt_target(reply_error, &bad_id);
    let apply_error = TeffService::apply_accepted(
        &path,
        &corrupted_view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: bad_id.clone(),
        },
    )
    .expect_err("ordinary apply refuses corrupt target");
    assert_corrupt_target(apply_error, &bad_id);
    let commit_error = TeffService::git_commit_signed(
        &repo,
        &GitCommitRequest {
            expected_head: Some(base_commit.clone()),
            message: "corrupt commit refused".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: corrupted_view.content_token.clone(),
            }],
        },
    )
    .expect_err("corrupt document must not commit");
    assert_eq!(commit_error.code(), "validation_error");
    assert_eq!(head(&repo), base_commit);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(contains_subslice(&corrupted, &before));

    let recovered = TeffService::recover_document(
        &path,
        &corrupted_view.content_token,
        &RecoveryRequest {
            actor: "bob".to_owned(),
            reason: "explicit acceptance".to_owned(),
            mode: RecoveryMode::AcceptCurrentBytes {
                discussion_id: bad_id.clone(),
            },
        },
    )
    .expect("explicit recovery");
    assert!(recovered.document.valid);
    assert!(recovered.receipt.remaining_quarantine.spans.is_empty());
    assert_eq!(recovered.receipt.target, bad_id);
    let commit = commit_document(
        &repo,
        "docs/doc.md",
        &recovered.document.content_token,
        Some(base_commit),
        "explicit recovery",
    );
    assert_commit_signed(&repo, &commit);
    assert_eq!(head(&repo), commit);
    assert!(TeffService::git_status(&repo).unwrap().clean);
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}
