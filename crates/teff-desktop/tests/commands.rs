use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use teff_desktop_lib::{
    CommandError, add_comment, add_suggestion, apply_accepted, create_directory, create_document,
    decide, direct_edit, document_fingerprint, git_commit_signed, git_push_main,
    git_recent_commits, git_remotes, git_repo_root, git_status, git_user_identity,
    list_workspace_files, open_document, reattach, recover_document, reload_document,
    rename_document, reply, resolve_semantic_conflicts, semantic_merge, suggest,
};
use teff_service::{
    AddCommentRequest, AddSuggestionRequest, ApplyAcceptedRequest, BodyConflictResolution,
    BodyEdit, ContentToken, DecideRequest, DecisionChoice, DirectEditRequest,
    DiscussionConflictResolution, DocumentToken, GitCommitRequest, GitPushRequest, MergeBodyChoice,
    MergeDiscussionChoice, ReattachRequest, RecoveryMode, RecoveryRequest, ReplyRequest,
    ResolveSemanticConflictsRequest, SemanticConflictPlan, SemanticMergeRequest, SuggestRequest,
};
use tempfile::TempDir;

fn open_temp(
    dir: &TempDir,
    name: &str,
    body: &str,
) -> (std::path::PathBuf, teff_service::DocumentView) {
    let path = dir.path().join(name);
    fs::write(&path, body).expect("write document");
    let view = open_document(path.display().to_string()).expect("open document");
    (path, view)
}

#[test]
fn review_commands_roundtrip_comment_suggestion_apply_and_direct_edit() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = open_temp(&dir, "doc.md", "Hello world\n");
    let path_text = path.display().to_string();
    assert!(view.valid);
    assert_eq!(view.body, "Hello world\n");

    let view = add_comment(
        path_text.clone(),
        view.content_token.clone(),
        AddCommentRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 5,
            text: "Greet".to_owned(),
        },
    )
    .expect("add comment");
    let discussion_id = view.discussions[0].id.clone();
    assert_eq!(view.discussions[0].thread_status, "open");

    let view = reply(
        path_text.clone(),
        view.content_token.clone(),
        ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            body: "Agreed".to_owned(),
        },
    )
    .expect("reply");
    assert_eq!(view.discussions[0].events.len(), 2);

    let view = suggest(
        path_text.clone(),
        view.content_token.clone(),
        SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hi".to_owned(),
            reason: "shorter".to_owned(),
        },
    )
    .expect("suggest");
    let version_id = view.discussions[0].proposals[0].version.id.clone();
    assert_eq!(view.discussions[0].proposals[0].verdict, "pending");

    let view = decide(
        path_text.clone(),
        view.content_token.clone(),
        DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept");
    assert_eq!(view.discussions[0].proposals[0].verdict, "accepted");

    let view = apply_accepted(
        path_text.clone(),
        view.content_token.clone(),
        ApplyAcceptedRequest {
            discussion_id: discussion_id.clone(),
        },
    )
    .expect("apply");
    assert!(view.body.starts_with("Hi world"));
    assert!(view.discussions[0].synced);

    let before_edit = view.body.clone();
    let world_start = before_edit
        .find("world")
        .expect("world remains in the body");
    let world_end = world_start + "world".len();
    let expected_body = format!(
        "X{}there{}",
        &before_edit[..world_start],
        &before_edit[world_end..]
    );
    let view = direct_edit(
        path_text.clone(),
        view.content_token.clone(),
        DirectEditRequest {
            edits: vec![
                BodyEdit {
                    start: 0,
                    end: 0,
                    replacement: b"X".to_vec(),
                },
                BodyEdit {
                    start: world_start,
                    end: world_end,
                    replacement: b"there".to_vec(),
                },
            ],
        },
    )
    .expect("ordered body edits");
    assert_eq!(view.body, expected_body);
    assert!(view.valid);
    let reloaded = reload_document(path_text).expect("reload");
    assert_eq!(reloaded.body, expected_body);
    assert_eq!(reloaded.content_token, view.content_token);
}

#[test]
fn add_suggestion_and_reattach_commands_update_only_target() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = open_temp(&dir, "doc.md", "alpha beta gamma\n");
    let path_text = path.display().to_string();

    let view = add_suggestion(
        path_text.clone(),
        view.content_token.clone(),
        AddSuggestionRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 5,
            replacement: "A".to_owned(),
            reason: "shorten".to_owned(),
            comment: Some("Please check".to_owned()),
        },
    )
    .expect("add suggestion");
    assert_eq!(view.discussions.len(), 1);
    let discussion_id = view.discussions[0].id.clone();
    let original_version = view.discussions[0].proposals[0].clone();
    assert_eq!(view.discussions[0].events.len(), 2);

    let view = reattach(
        path_text,
        view.content_token.clone(),
        ReattachRequest {
            actor: "alice".to_owned(),
            discussion_id,
            start: 11,
            end: 16,
            reason: "moved target".to_owned(),
        },
    )
    .expect("reattach");
    assert_eq!(view.discussions[0].anchor.marker_endpoint, 16);
    assert_eq!(view.discussions[0].anchor.byte_length, 5);
    assert_eq!(view.discussions[0].proposals[0], original_version);
    assert_eq!(view.discussions[0].health, "clean");
    assert!(view.valid);
}

#[test]
fn stale_token_returns_serializable_error_code_and_leaves_file_unchanged() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = open_temp(&dir, "doc.md", "Hello\n");
    let path_text = path.display().to_string();
    let stale = view.content_token.clone();
    let updated = add_comment(
        path_text.clone(),
        view.content_token.clone(),
        AddCommentRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 5,
            text: "first".to_owned(),
        },
    )
    .expect("comment");
    let before = fs::read(&path).expect("read");
    let discussion_id = updated.discussions[0].id.clone();
    let error = reply(
        path_text,
        stale,
        ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id,
            body: "late".to_owned(),
        },
    )
    .expect_err("stale token must fail");
    assert_eq!(error.code, "stale_content_token");
    assert!(error.message.contains("stale content token"));
    assert_eq!(fs::read(&path).expect("read"), before);
    let json = serde_json::to_value(&error).expect("serialize error");
    assert_eq!(json["code"], "stale_content_token");
    assert!(json["message"].as_str().is_some());

    let manual = CommandError::new("custom", "message");
    assert_eq!(manual.code, "custom");
    let token = ContentToken::from_bytes(b"x");
    assert_eq!(token.as_str().len(), 40);
}

fn git(cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run git")
}

#[test]
fn git_status_command_reports_main_branch_and_repository_errors() {
    let dir = TempDir::new().expect("tempdir");
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).expect("mkdir");
    let init = git(&repo, &["init", "-q", "-b", "main"]);
    assert!(
        init.status.success(),
        "git init failed: {}",
        String::from_utf8_lossy(&init.stderr)
    );
    let status = git_status(repo.display().to_string()).expect("status");
    assert!(status.on_main);
    assert_eq!(status.branch.as_deref(), Some("main"));
    assert!(status.clean);
    assert_eq!(status.commit, None);

    fs::create_dir_all(repo.join("docs")).expect("mkdir docs");
    let root = git_repo_root(repo.join("docs").display().to_string()).expect("repo root");
    assert_eq!(
        fs::canonicalize(root).expect("canonical root"),
        fs::canonicalize(&repo).expect("canonical repo")
    );
    let missing_root = git_repo_root(dir.path().join("not-a-repo").display().to_string())
        .expect_err("missing repo root");
    assert_eq!(missing_root.code, "git_error");

    let missing = git_status(dir.path().join("not-a-repo").display().to_string())
        .expect_err("non-repository must fail");
    assert_eq!(missing.code, "git_error");
    assert!(!missing.message.is_empty());

    // A second call keeps the command adapter stateless.
    let again = git_status(repo.display().to_string()).expect("status again");
    assert_eq!(again.branch.as_deref(), Some("main"));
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

fn configure_signing(repo: &Path, key: &Path, allowed: &Path) {
    git_ok(repo, &["config", "user.name", "Teff Desktop Test"]);
    git_ok(repo, &["config", "user.email", "teff-desktop@example.com"]);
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

fn init_signed_repo(dir: &TempDir, name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let key = dir.path().join("id_ed25519");
    let keygen = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f", key.to_str().unwrap()])
        .status()
        .expect("run ssh-keygen");
    assert!(keygen.success(), "ssh-keygen failed");
    let public = fs::read_to_string(key.with_extension("pub")).expect("public key");
    let allowed = dir.path().join("allowed_signers");
    fs::write(
        &allowed,
        format!("teff-desktop@example.com {}\n", public.trim()),
    )
    .expect("write allowed signers");
    let repo = dir.path().join(name);
    fs::create_dir_all(&repo).expect("create repo");
    git_ok(&repo, &["init", "-q", "-b", "main"]);
    configure_signing(&repo, &key, &allowed);
    (repo, key, allowed)
}

fn init_bare_remote(dir: &TempDir, name: &str) -> PathBuf {
    let remote = dir.path().join(name);
    fs::create_dir_all(&remote).expect("create bare remote");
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
            "--branch",
            "main",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    configure_signing(&clone, key, allowed);
    clone
}

fn corrupt_discussion_root(raw: &str, root: &str) -> String {
    let corrupted = raw.replace(
        &format!("root=\"{root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
    );
    assert_ne!(raw, corrupted, "fixture root must be replaced");
    corrupted
}

#[test]
fn recovery_command_requires_actor_reason_token_and_removes_discussion() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = open_temp(&dir, "doc.md", "aa bb cc\n");
    let path_text = path.display().to_string();
    let view = add_comment(
        path_text.clone(),
        view.content_token,
        AddCommentRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 2,
            text: "first".to_owned(),
        },
    )
    .expect("first comment");
    let first_id = view.discussions[0].id.clone();
    let view = add_comment(
        path_text.clone(),
        view.content_token,
        AddCommentRequest {
            actor: "alice".to_owned(),
            start: 6,
            end: 8,
            text: "second".to_owned(),
        },
    )
    .expect("second comment");
    let second = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != first_id)
        .expect("second discussion");
    let second_id = second.id.clone();
    let second_root = second.root.clone().expect("second root");

    let valid_raw = fs::read_to_string(&path).expect("read valid");
    let corrupt_raw = corrupt_discussion_root(&valid_raw, &second_root);
    fs::write(&path, &corrupt_raw).expect("write corrupt");
    let corrupt_token = ContentToken::from_bytes(corrupt_raw.as_bytes());
    let corrupt_view = open_document(path_text.clone()).expect("open corrupt");
    assert!(!corrupt_view.valid);

    let missing_actor = recover_document(
        path_text.clone(),
        corrupt_token.clone(),
        RecoveryRequest {
            actor: "   ".to_owned(),
            reason: "remove damaged discussion".to_owned(),
            mode: RecoveryMode::RemoveDiscussion {
                discussion_id: second_id.clone(),
            },
        },
    )
    .expect_err("missing actor");
    assert_eq!(missing_actor.code, "invalid_recovery_request");
    assert_eq!(
        fs::read(&path).expect("read unchanged"),
        corrupt_raw.as_bytes()
    );

    let missing_reason = recover_document(
        path_text.clone(),
        corrupt_token.clone(),
        RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "  ".to_owned(),
            mode: RecoveryMode::RemoveDiscussion {
                discussion_id: second_id.clone(),
            },
        },
    )
    .expect_err("missing reason");
    assert_eq!(missing_reason.code, "invalid_recovery_request");
    assert_eq!(
        fs::read(&path).expect("read unchanged"),
        corrupt_raw.as_bytes()
    );

    let stale = recover_document(
        path_text.clone(),
        ContentToken::from_bytes(b"stale token"),
        RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "remove damaged discussion".to_owned(),
            mode: RecoveryMode::RemoveDiscussion {
                discussion_id: second_id.clone(),
            },
        },
    )
    .expect_err("stale token");
    assert_eq!(stale.code, "stale_content_token");
    assert_eq!(
        fs::read(&path).expect("read unchanged"),
        corrupt_raw.as_bytes()
    );

    let recovered = recover_document(
        path_text.clone(),
        corrupt_token,
        RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "remove damaged discussion".to_owned(),
            mode: RecoveryMode::RemoveDiscussion {
                discussion_id: second_id.clone(),
            },
        },
    )
    .expect("remove discussion recovery");
    assert!(recovered.document.valid);
    assert_eq!(recovered.document.discussions.len(), 1);
    assert_eq!(recovered.document.discussions[0].id, first_id);
    assert_eq!(recovered.receipt.target, second_id);
    assert_eq!(recovered.receipt.actor, "alice");
    assert_eq!(recovered.receipt.reason, "remove damaged discussion");
    assert_eq!(
        recovered.receipt.mode,
        RecoveryMode::RemoveDiscussion {
            discussion_id: second_id,
        }
    );
    assert!(recovered.receipt.remaining_quarantine.spans.is_empty());
    let receipt_json = serde_json::to_value(&recovered.receipt).expect("receipt JSON");
    assert_eq!(receipt_json["mode"]["mode"], "remove_discussion");
    assert_ne!(
        fs::read(&path).expect("read recovered"),
        corrupt_raw.as_bytes()
    );
    assert!(reload_document(path_text).expect("reload").valid);
}

#[test]
fn recovery_command_restore_commit_and_accept_current_bytes_modes() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    fs::create_dir_all(repo.join("docs")).expect("mkdir docs");
    let doc_path = repo.join("docs/doc.md");
    fs::write(&doc_path, "base line\n").expect("write base");
    let doc_text = doc_path.display().to_string();
    let base_view = open_document(doc_text.clone()).expect("open base");
    let base_view = add_comment(
        doc_text.clone(),
        base_view.content_token,
        AddCommentRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 4,
            text: "base note".to_owned(),
        },
    )
    .expect("base comment");
    let base_token = base_view.content_token.clone();
    let base_root = base_view.discussions[0]
        .root
        .clone()
        .expect("base discussion root");
    let base_commit = git_commit_signed(
        repo.display().to_string(),
        GitCommitRequest {
            expected_head: None,
            message: "base".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: base_token.clone(),
            }],
        },
    )
    .expect("base commit")
    .commit;
    let base_raw = fs::read(&doc_path).expect("read base bytes");

    let valid_raw = String::from_utf8(base_raw.clone()).expect("utf8");
    let corrupt_raw = corrupt_discussion_root(&valid_raw, &base_root);
    fs::write(&doc_path, &corrupt_raw).expect("write corrupt");
    let corrupt_view = open_document(doc_text.clone()).expect("open corrupt");
    assert!(!corrupt_view.valid);

    let missing_commit = recover_document(
        doc_text.clone(),
        corrupt_view.content_token.clone(),
        RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "restore last good".to_owned(),
            mode: RecoveryMode::RestoreFromCommit {
                commit: "   ".to_owned(),
            },
        },
    )
    .expect_err("missing commit target");
    assert_eq!(missing_commit.code, "invalid_restore_target");

    let restored = recover_document(
        doc_text.clone(),
        corrupt_view.content_token.clone(),
        RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "restore last good".to_owned(),
            mode: RecoveryMode::RestoreFromCommit {
                commit: base_commit.clone(),
            },
        },
    )
    .expect("restore from commit");
    assert!(restored.document.valid);
    assert_eq!(restored.document.content_token, base_token);
    assert_eq!(fs::read(&doc_path).expect("read restored"), base_raw);
    assert_eq!(restored.receipt.target, base_commit);
    assert_eq!(
        restored.receipt.mode,
        RecoveryMode::RestoreFromCommit {
            commit: base_commit,
        }
    );
    assert!(restored.receipt.remaining_quarantine.spans.is_empty());
    let restore_json = serde_json::to_value(&restored.receipt).expect("restore JSON");
    assert_eq!(restore_json["mode"]["mode"], "restore_from_commit");

    let target_id = restored.document.discussions[0].id.clone();
    let target_root = restored.document.discussions[0]
        .root
        .clone()
        .expect("restored root");
    let corrupt_again = corrupt_discussion_root(&valid_raw, &target_root);
    fs::write(&doc_path, &corrupt_again).expect("write corrupt again");
    let corrupt_again_view = open_document(doc_text.clone()).expect("open corrupt again");
    let accepted = recover_document(
        doc_text,
        corrupt_again_view.content_token,
        RecoveryRequest {
            actor: "bob".to_owned(),
            reason: "accept current bytes".to_owned(),
            mode: RecoveryMode::AcceptCurrentBytes {
                discussion_id: target_id.clone(),
            },
        },
    )
    .expect("accept current bytes");
    assert!(accepted.document.valid);
    assert_eq!(accepted.receipt.target, target_id);
    assert_eq!(
        accepted.receipt.mode,
        RecoveryMode::AcceptCurrentBytes {
            discussion_id: target_id,
        }
    );
    assert!(accepted.receipt.remaining_quarantine.spans.is_empty());
    let audit = accepted.document.discussions[0]
        .events
        .iter()
        .find(|event| event.kind == "recover")
        .expect("recovery audit event");
    assert_eq!(audit.actor.as_deref(), Some("bob"));
    assert_eq!(audit.reason.as_deref(), Some("accept current bytes"));
    let accept_json = serde_json::to_value(&accepted.receipt).expect("accept JSON");
    assert_eq!(accept_json["mode"]["mode"], "accept_current_bytes");
}

#[test]
fn semantic_merge_and_resolve_commands_complete_one_signed_merge() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::create_dir_all(repo.join("docs")).expect("mkdir docs");
    let doc_path = repo.join("docs/doc.md");
    fs::write(&doc_path, "base line\nsecond\n").expect("write base");

    let base_view = open_document(doc_path.display().to_string()).expect("open base");
    let base_view = add_comment(
        doc_path.display().to_string(),
        base_view.content_token,
        AddCommentRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 4,
            text: "base note".to_owned(),
        },
    )
    .expect("base comment");
    let base_token = base_view.content_token;
    let base_commit = git_commit_signed(
        repo.display().to_string(),
        GitCommitRequest {
            expected_head: None,
            message: "base".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: base_token.clone(),
            }],
        },
    )
    .expect("base commit")
    .commit;
    let push = git_push_main(
        repo.display().to_string(),
        GitPushRequest {
            expected_head: base_commit.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect("base push");
    assert_eq!(push.status, "new_branch");

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let clone_doc = clone.join("docs/doc.md");
    let theirs_view = open_document(clone_doc.display().to_string()).expect("open clone");
    let theirs_view = direct_edit(
        clone_doc.display().to_string(),
        theirs_view.content_token,
        DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 4,
                replacement: b"theirs".to_vec(),
            }],
        },
    )
    .expect("theirs edit");
    let theirs_token = theirs_view.content_token;
    let theirs_commit = git_commit_signed(
        clone.display().to_string(),
        GitCommitRequest {
            expected_head: Some(base_commit.clone()),
            message: "theirs".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: theirs_token,
            }],
        },
    )
    .expect("theirs commit")
    .commit;
    git_push_main(
        clone.display().to_string(),
        GitPushRequest {
            expected_head: theirs_commit.clone(),
            remote: "origin".to_owned(),
        },
    )
    .expect("theirs push");

    let ours_view = open_document(doc_path.display().to_string()).expect("open ours");
    let ours_view = direct_edit(
        doc_path.display().to_string(),
        ours_view.content_token,
        DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 4,
                replacement: b"ours".to_vec(),
            }],
        },
    )
    .expect("ours edit");
    let ours_token = ours_view.content_token;
    let ours_commit = git_commit_signed(
        repo.display().to_string(),
        GitCommitRequest {
            expected_head: Some(base_commit.clone()),
            message: "ours".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: ours_token.clone(),
            }],
        },
    )
    .expect("ours commit")
    .commit;

    let documents = vec![DocumentToken {
        path: "docs/doc.md".to_owned(),
        content_token: ours_token,
    }];
    let merged = semantic_merge(
        repo.display().to_string(),
        SemanticMergeRequest {
            expected_head: ours_commit.clone(),
            remote: "origin".to_owned(),
            documents: documents.clone(),
        },
    )
    .expect("semantic merge conflict report");
    assert_eq!(merged.status, "conflicts");
    assert!(merged.merge_commit.is_none());
    let report = merged.conflict_report.clone().expect("conflict report");
    assert_eq!(report.documents.len(), 1);
    assert!(!report.documents[0].body.is_empty());
    assert_eq!(
        git_ok(&repo, &["rev-parse", "HEAD"]).trim(),
        ours_commit.as_str()
    );
    assert!(
        git(&repo, &["rev-parse", "--verify", "MERGE_HEAD"])
            .status
            .code()
            != Some(0)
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
    let mut plans = BTreeMap::new();
    plans.insert("docs/doc.md".to_owned(), plan);
    let resolved = resolve_semantic_conflicts(
        repo.display().to_string(),
        ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs.clone(),
            remote: "origin".to_owned(),
            documents,
            plans,
        },
    )
    .expect("semantic conflict resolution");
    assert_eq!(resolved.status, "clean");
    let merge_commit = resolved.merge_commit.expect("merge commit");
    assert_eq!(resolved.parents, vec![ours_commit.clone(), theirs_commit]);
    let verify = git(&repo, &["verify-commit", &merge_commit]);
    assert!(
        verify.status.success(),
        "merge commit must be signed: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), merge_commit);
    let reopened = open_document(doc_path.display().to_string()).expect("open merged");
    assert!(reopened.body.starts_with("ours line\nsecond\n"));
    assert!(
        git_status(repo.display().to_string())
            .expect("status")
            .clean
    );
}

#[test]
fn workspace_commands_list_create_rename_fingerprint_and_git_metadata() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "workspace");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );

    let sub_dir =
        create_directory(repo.join("docs/specs").display().to_string()).expect("create directory");
    assert!(Path::new(&sub_dir).is_dir());

    let doc_path = repo.join("docs/specs/design.md");
    let created = create_document(doc_path.display().to_string(), None).expect("create doc");
    assert!(created.valid);
    assert!(created.body.starts_with("# design"));

    // Refuses overwrite
    let duplicate = create_document(doc_path.display().to_string(), Some("x".to_owned()))
        .expect_err("duplicate must fail");
    assert_eq!(duplicate.code, "io_error");

    // Add a comment and verify listing counts it
    let commented = add_comment(
        doc_path.display().to_string(),
        created.content_token.clone(),
        AddCommentRequest {
            actor: "alice".to_owned(),
            start: 2,
            end: 8,
            text: "Looks good".to_owned(),
        },
    )
    .expect("add comment");

    let listing = list_workspace_files(repo.display().to_string()).expect("list workspace");
    assert!(listing.repo_root.is_some());
    let file_entry = listing
        .entries
        .iter()
        .find(|entry| entry.relative_path == "docs/specs/design.md")
        .expect("find design.md");
    assert!(!file_entry.is_dir);
    assert_eq!(file_entry.open_discussions, 1);
    assert!(file_entry.valid);
    assert!(file_entry.inspected);

    let fp = document_fingerprint(doc_path.display().to_string()).expect("fingerprint");
    assert_eq!(fp.content_token, commented.content_token.as_str());

    let identity = git_user_identity(Some(repo.display().to_string())).expect("identity");
    assert_eq!(identity.name.as_deref(), Some("Teff Desktop Test"));
    assert_eq!(identity.email.as_deref(), Some("teff-desktop@example.com"));

    let remotes = git_remotes(repo.display().to_string()).expect("remotes");
    assert_eq!(remotes, vec!["origin".to_owned()]);

    // Unborn repo returns empty commits cleanly
    let unborn_commits =
        git_recent_commits(repo.display().to_string(), None, Some(10)).expect("unborn commits");
    assert!(unborn_commits.is_empty());

    // Commit and check recent commits
    let commit = git_commit_signed(
        repo.display().to_string(),
        GitCommitRequest {
            expected_head: None,
            message: "Initial spec".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/specs/design.md".to_owned(),
                content_token: commented.content_token,
            }],
        },
    )
    .expect("commit");
    let commits = git_recent_commits(
        repo.display().to_string(),
        Some("docs/specs/design.md".to_owned()),
        Some(5),
    )
    .expect("recent commits");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].sha, commit.commit);
    assert_eq!(commits[0].subject, "Initial spec");

    let renamed = rename_document(
        doc_path.display().to_string(),
        repo.join("docs/specs/architecture.md")
            .display()
            .to_string(),
    )
    .expect("rename");
    assert!(Path::new(&renamed).exists());
    assert!(!doc_path.exists());

    let invalid = rename_document(
        renamed.clone(),
        repo.join("docs/specs/architecture").display().to_string(),
    )
    .expect_err("extensionless rename must fail");
    assert_eq!(invalid.code, "invalid_path");
}
