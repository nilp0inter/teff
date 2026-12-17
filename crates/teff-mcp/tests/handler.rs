use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use serde_json::Value;
use teff_mcp::{
    AddCommentParams, AddSuggestionParams, ApplyAcceptedParams, BodyConflictResolutionParam,
    BodyEditParam, CheckParams, CommitDocumentParam, DecideParams, DecisionParam, DirectEditParams,
    DiscussionConflictResolutionParam, DocumentParams, GitCommitParams, GitFetchMergeParams,
    GitPushParams, GitStatusParams, MergeBodyChoiceParam, MergeDiscussionChoiceParam,
    ReattachParams, RecoverDocumentParams, RecoveryModeParam, ReopenParams, ReplyParams,
    ResolveParams, ResolveSemanticConflictsParams, SemanticConflictPlanParam, SemanticMergeParams,
    SuggestRevisionParams, TeffMcpServer,
};
use tempfile::TempDir;

const MALFORMED_XML: &[u8] = include_bytes!("../../teff-format/tests/fixtures/malformed-xml.md");

fn server() -> TeffMcpServer {
    TeffMcpServer::new()
}

fn path_string(path: &Path) -> String {
    path.to_str().expect("utf-8 path").to_owned()
}

fn write_document(dir: &TempDir, name: &str, contents: &str) -> PathBuf {
    let path = dir.path().join(name);
    fs::write(&path, contents).expect("write document");
    path
}

fn success(result: CallToolResult) -> Value {
    assert_ne!(
        result.is_error,
        Some(true),
        "unexpected tool error: {:?}",
        result.structured_content
    );
    result
        .structured_content
        .expect("structured success content")
}

fn failure(result: CallToolResult) -> Value {
    assert_eq!(result.is_error, Some(true), "expected a tool error");
    let value = result.structured_content.expect("structured error content");
    assert!(
        value.get("error").is_some(),
        "missing error envelope: {value}"
    );
    value
}

fn error_code(value: &Value) -> &str {
    value["error"]["code"].as_str().expect("error code string")
}

fn token_of(view: &Value) -> String {
    view["content_token"]
        .as_str()
        .expect("content token string")
        .to_owned()
}

fn open(server: &TeffMcpServer, path: &Path) -> Value {
    success(server.open(Parameters(DocumentParams {
        path: path_string(path),
    })))
}

fn add_comment(server: &TeffMcpServer, path: &Path, token: &str) -> Value {
    add_comment_span(server, path, token, 0, 5, "Please shorten the greeting.")
}

fn add_comment_span(
    server: &TeffMcpServer,
    path: &Path,
    token: &str,
    start: usize,
    end: usize,
    text: &str,
) -> Value {
    success(server.add_comment(Parameters(AddCommentParams {
        path: path_string(path),
        content_token: token.to_owned(),
        actor: "agent-reviewer".to_owned(),
        start,
        end,
        text: text.to_owned(),
    })))
}

#[test]
fn open_and_reload_are_read_only_and_observe_external_edits() {
    let dir = TempDir::new().expect("tempdir");
    let path = write_document(&dir, "read.md", "Hello world\n");
    let original = fs::read(&path).expect("read original");
    let server = server();

    let opened = open(&server, &path);
    assert_eq!(opened["body"], "Hello world\n");
    assert_eq!(opened["valid"], true);
    let first_token = token_of(&opened);
    assert_eq!(first_token.len(), 40);
    assert_eq!(fs::read(&path).expect("unchanged bytes"), original);

    fs::write(&path, "External text\n").expect("external edit");
    let reloaded = success(server.reload(Parameters(DocumentParams {
        path: path_string(&path),
    })));
    assert_eq!(reloaded["body"], "External text\n");
    assert_ne!(token_of(&reloaded), first_token);
    assert_eq!(reloaded["content_token"], token_of(&open(&server, &path)));
}

#[test]
fn comment_revision_decision_apply_resolve_reopen_and_direct_edit_flow() {
    let dir = TempDir::new().expect("tempdir");
    let path = write_document(&dir, "flow.md", "Hello world\n");
    let server = server();

    let view = open(&server, &path);
    let token0 = token_of(&view);
    let view = add_comment(&server, &path, &token0);
    let discussion_id = view["discussions"][0]["id"]
        .as_str()
        .expect("discussion id")
        .to_owned();
    assert!(view["body"].as_str().unwrap().starts_with("Hello world\n"));
    let token1 = token_of(&view);
    assert_ne!(token1, token0);

    let view = success(server.reply(Parameters(ReplyParams {
        path: path_string(&path),
        content_token: token1.clone(),
        actor: "second-contributor".to_owned(),
        discussion_id: discussion_id.clone(),
        body: "Agreed.".to_owned(),
    })));
    assert!(
        view["discussions"][0]["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["kind"] == "reply")
    );
    let token2 = token_of(&view);

    let view = success(server.suggest_revision(Parameters(SuggestRevisionParams {
        path: path_string(&path),
        content_token: token2,
        actor: "agent-reviewer".to_owned(),
        discussion_id: discussion_id.clone(),
        replacement: "Hi".to_owned(),
        reason: Some("shorter".to_owned()),
    })));
    let version_id = view["discussions"][0]["proposals"][0]["version"]["id"]
        .as_str()
        .expect("proposal version id")
        .to_owned();
    let token3 = token_of(&view);

    let view = success(server.decide(Parameters(DecideParams {
        path: path_string(&path),
        content_token: token3,
        actor: "agent-reviewer".to_owned(),
        discussion_id: discussion_id.clone(),
        version_id,
        decision: DecisionParam::Accept,
        seen_versions: None,
    })));
    assert_eq!(
        view["discussions"][0]["proposals"][0]["verdict"],
        "accepted"
    );

    let view = success(server.apply_accepted(Parameters(ApplyAcceptedParams {
        path: path_string(&path),
        content_token: token_of(&view),
        discussion_id: discussion_id.clone(),
    })));
    assert!(view["body"].as_str().unwrap().starts_with("Hi world\n"));
    assert_eq!(view["valid"], true);
    assert_eq!(view["discussions"][0]["synced"], true);

    let view = success(server.resolve(Parameters(ResolveParams {
        path: path_string(&path),
        content_token: token_of(&view),
        actor: "agent-reviewer".to_owned(),
        discussion_id: discussion_id.clone(),
    })));
    assert_eq!(view["discussions"][0]["thread_status"], "resolved");

    let view = success(server.reopen(Parameters(ReopenParams {
        path: path_string(&path),
        content_token: token_of(&view),
        actor: "second-contributor".to_owned(),
        discussion_id,
        body: "One more follow-up.".to_owned(),
    })));
    assert_eq!(view["discussions"][0]["thread_status"], "reopened");

    let view = success(server.direct_edit(Parameters(DirectEditParams {
        path: path_string(&path),
        content_token: token_of(&view),
        edits: vec![BodyEditParam {
            start: 0,
            end: 0,
            replacement: "X".to_owned(),
        }],
    })));
    assert!(view["body"].as_str().unwrap().starts_with("XHi world\n"));
    assert_eq!(view["discussions"][0]["synced"], true);
    assert!(fs::read_to_string(&path).unwrap().starts_with("XHi"));
}

#[test]
fn add_suggestion_then_reattach_after_target_change_and_apply() {
    let dir = TempDir::new().expect("tempdir");
    let path = write_document(&dir, "suggest.md", "Hello world\n");
    let original = fs::read(&path).expect("read original");
    let server = server();

    let view = open(&server, &path);
    let view = success(server.add_suggestion(Parameters(AddSuggestionParams {
        path: path_string(&path),
        content_token: token_of(&view),
        actor: "agent-reviewer".to_owned(),
        start: 0,
        end: 5,
        replacement: "Hi".to_owned(),
        reason: Some("shorter greeting".to_owned()),
        comment: Some("Prefer the shorter form.".to_owned()),
    })));
    assert!(view["body"].as_str().unwrap().starts_with("Hello world\n"));
    assert_ne!(fs::read(&path).unwrap(), original);
    let discussion = &view["discussions"][0];
    let discussion_id = discussion["id"].as_str().unwrap().to_owned();
    let occurrence = discussion["occurrence"].as_str().unwrap().to_owned();
    let old_version_id = discussion["proposals"][0]["version"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(discussion["proposals"][0]["verdict"], "pending");
    assert!(
        discussion["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["kind"] == "comment")
    );

    let view = success(server.direct_edit(Parameters(DirectEditParams {
        path: path_string(&path),
        content_token: token_of(&view),
        edits: vec![BodyEditParam {
            start: 0,
            end: 5,
            replacement: "Howdy".to_owned(),
        }],
    })));
    assert_eq!(view["discussions"][0]["health"], "desync");

    let view = success(server.reattach(Parameters(ReattachParams {
        path: path_string(&path),
        content_token: token_of(&view),
        actor: "agent-reviewer".to_owned(),
        discussion_id: discussion_id.clone(),
        start: 0,
        end: 5,
        reason: "target text changed".to_owned(),
    })));
    let discussion = &view["discussions"][0];
    assert_eq!(discussion["synced"], true);
    assert_eq!(discussion["anchor"]["byte_length"], 5);
    assert_ne!(discussion["occurrence"], occurrence);
    assert!(
        discussion["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["kind"] == "reattach")
    );

    let view = success(server.suggest_revision(Parameters(SuggestRevisionParams {
        path: path_string(&path),
        content_token: token_of(&view),
        actor: "agent-reviewer".to_owned(),
        discussion_id: discussion_id.clone(),
        replacement: "Hi".to_owned(),
        reason: Some("fresh proposal after reattach".to_owned()),
    })));
    let version_id = view["discussions"][0]["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|proposal| {
            proposal["verdict"] == "pending"
                && proposal["version"]["id"].as_str() != Some(old_version_id.as_str())
        })
        .expect("fresh pending proposal")["version"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(version_id, old_version_id);

    let view = success(server.decide(Parameters(DecideParams {
        path: path_string(&path),
        content_token: token_of(&view),
        actor: "agent-reviewer".to_owned(),
        discussion_id: discussion_id.clone(),
        version_id,
        decision: DecisionParam::Accept,
        seen_versions: None,
    })));
    let view = success(server.apply_accepted(Parameters(ApplyAcceptedParams {
        path: path_string(&path),
        content_token: token_of(&view),
        discussion_id,
    })));
    assert!(view["body"].as_str().unwrap().starts_with("Hi world\n"));
    assert_eq!(view["valid"], true);
}

#[test]
fn stale_content_token_returns_structured_error_with_details_and_no_write() {
    let dir = TempDir::new().expect("tempdir");
    let path = write_document(&dir, "stale.md", "Hello world\n");
    let server = server();

    let view = open(&server, &path);
    let stale_token = token_of(&view);
    let view = add_comment(&server, &path, &stale_token);
    let current_token = token_of(&view);
    let discussion_id = view["discussions"][0]["id"].as_str().unwrap().to_owned();
    let before = fs::read(&path).expect("read before");

    let error = failure(server.reply(Parameters(ReplyParams {
        path: path_string(&path),
        content_token: stale_token.clone(),
        actor: "agent-reviewer".to_owned(),
        discussion_id,
        body: "late reply".to_owned(),
    })));
    assert_eq!(error_code(&error), "stale_content_token");
    assert_eq!(error["error"]["details"]["expected"], stale_token);
    assert_eq!(error["error"]["details"]["actual"], current_token);
    assert_eq!(fs::read(&path).expect("bytes unchanged"), before);
}

#[test]
fn invalid_paths_tokens_actors_and_uuids_are_rejected_as_structured_errors() {
    let dir = TempDir::new().expect("tempdir");
    fs::create_dir(dir.path().join("sub")).unwrap();
    let path = write_document(&dir, "valid.md", "Hello world\n");
    let server = server();
    let view = open(&server, &path);
    let valid_token = token_of(&view);
    let before = fs::read(&path).expect("read before");

    for bad_path in [
        "relative.md".to_owned(),
        path_string(&dir.path().join("sub/../valid.md")),
        String::new(),
        format!("{}\0tail", path_string(&path)),
    ] {
        let error = failure(server.open(Parameters(DocumentParams { path: bad_path })));
        assert_eq!(error_code(&error), "invalid_input");
    }

    let error = failure(server.add_comment(Parameters(AddCommentParams {
        path: path_string(&path),
        content_token: "not-a-token".to_owned(),
        actor: "agent-reviewer".to_owned(),
        start: 0,
        end: 2,
        text: "x".to_owned(),
    })));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(server.add_comment(Parameters(AddCommentParams {
        path: path_string(&path),
        content_token: valid_token.clone(),
        actor: "   ".to_owned(),
        start: 0,
        end: 2,
        text: "x".to_owned(),
    })));
    assert_eq!(error_code(&error), "invalid_input");

    for bad_uuid in [
        "0190A5E0-0000-7000-8000-0000000000A1",
        "550e8400-e29b-41d4-a716-446655440000",
        "0190a5e0-0000-7000-8000-0000000000a",
        "not-a-uuid",
    ] {
        let error = failure(server.reply(Parameters(ReplyParams {
            path: path_string(&path),
            content_token: valid_token.clone(),
            actor: "agent-reviewer".to_owned(),
            discussion_id: bad_uuid.to_owned(),
            body: "reply".to_owned(),
        })));
        assert_eq!(error_code(&error), "invalid_input", "{bad_uuid}");
    }

    let error = failure(server.check(Parameters(CheckParams {
        paths: Vec::new(),
        strict: None,
    })));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(server.git_status(Parameters(GitStatusParams {
        repo_path: "relative/repo".to_owned(),
    })));
    assert_eq!(error_code(&error), "invalid_input");

    let repo = TempDir::new().expect("repo tempdir");
    let error = failure(server.git_commit_signed(Parameters(GitCommitParams {
        repo_path: path_string(repo.path()),
        expected_head: Some("not-a-sha".to_owned()),
        message: "message".to_owned(),
        documents: vec![CommitDocumentParam {
            path: "docs/a.md".to_owned(),
            content_token: valid_token.clone(),
        }],
    })));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(server.git_commit_signed(Parameters(GitCommitParams {
        repo_path: path_string(repo.path()),
        expected_head: None,
        message: "message".to_owned(),
        documents: vec![CommitDocumentParam {
            path: "/absolute.md".to_owned(),
            content_token: valid_token.clone(),
        }],
    })));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(server.git_commit_signed(Parameters(GitCommitParams {
        repo_path: path_string(repo.path()),
        expected_head: None,
        message: "message".to_owned(),
        documents: vec![CommitDocumentParam {
            path: "docs/a.md".to_owned(),
            content_token: "short".to_owned(),
        }],
    })));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(server.git_push(Parameters(GitPushParams {
        repo_path: path_string(repo.path()),
        expected_head: "ABC".to_owned(),
        remote: "origin".to_owned(),
    })));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(server.git_fetch_merge(Parameters(GitFetchMergeParams {
        repo_path: path_string(repo.path()),
        expected_head: "ABC".to_owned(),
        remote: "origin".to_owned(),
    })));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(server.semantic_merge(Parameters(SemanticMergeParams {
        repo_path: path_string(repo.path()),
        expected_head: "not-a-sha".to_owned(),
        remote: "origin".to_owned(),
        documents: vec![CommitDocumentParam {
            path: "docs/a.md".to_owned(),
            content_token: valid_token.clone(),
        }],
    })));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(server.semantic_merge(Parameters(SemanticMergeParams {
        repo_path: path_string(repo.path()),
        expected_head: "0".repeat(40),
        remote: "origin".to_owned(),
        documents: vec![CommitDocumentParam {
            path: "../escape.md".to_owned(),
            content_token: valid_token.clone(),
        }],
    })));
    assert_eq!(error_code(&error), "invalid_input");

    let bad_plans = BTreeMap::from([(
        "docs/a.md".to_owned(),
        SemanticConflictPlanParam {
            body: vec![BodyConflictResolutionParam {
                index: 0,
                choice: MergeBodyChoiceParam::Theirs,
            }],
            discussions: vec![DiscussionConflictResolutionParam {
                discussion_id: "not-a-uuid".to_owned(),
                choice: MergeDiscussionChoiceParam::Ours,
            }],
        },
    )]);
    let error = failure(server.resolve_semantic_conflicts(Parameters(
        ResolveSemanticConflictsParams {
            repo_path: path_string(repo.path()),
            expected_head: "0".repeat(40),
            expected_theirs: "1".repeat(40),
            remote: "origin".to_owned(),
            documents: vec![CommitDocumentParam {
                path: "docs/a.md".to_owned(),
                content_token: valid_token.clone(),
            }],
            plans: bad_plans,
        },
    )));
    assert_eq!(error_code(&error), "invalid_input");

    let bad_plan_path = BTreeMap::from([(
        "../escape.md".to_owned(),
        SemanticConflictPlanParam::default(),
    )]);
    let error = failure(server.resolve_semantic_conflicts(Parameters(
        ResolveSemanticConflictsParams {
            repo_path: path_string(repo.path()),
            expected_head: "0".repeat(40),
            expected_theirs: "1".repeat(40),
            remote: "origin".to_owned(),
            documents: vec![CommitDocumentParam {
                path: "docs/a.md".to_owned(),
                content_token: valid_token.clone(),
            }],
            plans: bad_plan_path,
        },
    )));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(server.resolve_semantic_conflicts(Parameters(
        ResolveSemanticConflictsParams {
            repo_path: path_string(repo.path()),
            expected_head: "0".repeat(40),
            expected_theirs: "not-a-sha".to_owned(),
            remote: "origin".to_owned(),
            documents: vec![CommitDocumentParam {
                path: "docs/a.md".to_owned(),
                content_token: valid_token.clone(),
            }],
            plans: BTreeMap::new(),
        },
    )));
    assert_eq!(error_code(&error), "invalid_input");

    assert_eq!(fs::read(&path).expect("bytes unchanged"), before);
}

#[test]
fn check_reports_desync_after_edit_across_marker_without_writing() {
    let dir = TempDir::new().expect("tempdir");
    let path = write_document(&dir, "check.md", "Hello world\n");
    let server = server();
    let view = open(&server, &path);
    let commented = add_comment(&server, &path, &token_of(&view));
    let view = mcp_edit(&server, &path, &token_of(&commented), 0, 11, "Goodbye");
    assert_eq!(view["body"], "Goodbye\n");
    let discussion = &view["discussions"][0];
    assert_eq!(discussion["id"], commented["discussions"][0]["id"]);
    assert_eq!(discussion["anchor"]["marker_endpoint"], 7);
    assert_eq!(discussion["health"], "desync");
    assert_eq!(view["has_stale"], true);
    let before = fs::read(&path).expect("read before");

    let default_report = success(server.check(Parameters(CheckParams {
        paths: vec![path_string(&path)],
        strict: None,
    })));
    assert_eq!(default_report["strict"], false);
    assert_eq!(default_report["code"], 0);
    assert_eq!(default_report["status"], "ok");
    assert_eq!(default_report["files"][0]["has_stale"], true);
    assert!(
        default_report["files"][0]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| diagnostic["kind"] == "DesynchronizedTarget")
    );

    let strict_report = success(server.check(Parameters(CheckParams {
        paths: vec![path_string(&path)],
        strict: Some(true),
    })));
    assert_eq!(strict_report["strict"], true);
    assert_eq!(strict_report["code"], 1);
    assert_eq!(strict_report["status"], "invalid");
    assert_eq!(fs::read(&path).expect("bytes unchanged"), before);

    let missing = dir.path().join("missing.md");
    let report = success(server.check(Parameters(CheckParams {
        paths: vec![path_string(&path), path_string(&missing)],
        strict: Some(false),
    })));
    assert_eq!(report["code"], 2);
    assert_eq!(report["files"].as_array().unwrap().len(), 2);
    assert_eq!(report["files"][1]["readable"], false);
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
        "git {args:?} failed: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn init_repo(dir: &TempDir) -> (PathBuf, String) {
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).expect("create repo dir");
    git_ok(&repo, &["init", "-q", "-b", "main"]);
    git_ok(&repo, &["config", "user.name", "Teff Test"]);
    git_ok(&repo, &["config", "user.email", "teff@example.com"]);
    git_ok(&repo, &["config", "commit.gpgSign", "false"]);
    git_ok(&repo, &["config", "tag.gpgSign", "false"]);
    fs::write(repo.join("README.md"), "repo\n").expect("write readme");
    git_ok(&repo, &["add", "README.md"]);
    git_ok(&repo, &["commit", "-q", "-m", "initial"]);
    let head = git_ok(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    (repo, head)
}

#[test]
fn git_tools_enforce_head_token_branch_and_clean_worktree_guards() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, head) = init_repo(&dir);
    let repo_path = path_string(&repo);
    let stale_head = "0".repeat(40);
    let server = server();

    let status = success(server.git_status(Parameters(GitStatusParams {
        repo_path: repo_path.clone(),
    })));
    assert_eq!(status["on_main"], true);
    assert_eq!(status["branch"], "main");
    assert_eq!(status["commit"], head);
    assert_eq!(status["clean"], true);

    fs::create_dir_all(repo.join("docs")).unwrap();
    let document_path = repo.join("docs/note.md");
    fs::write(&document_path, "Hello world\n").expect("write document");
    let document = open(&server, &document_path);
    let document_token = token_of(&document);
    let document_relative = "docs/note.md".to_owned();

    let dirty_status = success(server.git_status(Parameters(GitStatusParams {
        repo_path: repo_path.clone(),
    })));
    assert_eq!(dirty_status["clean"], false);
    assert!(
        dirty_status["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["path"] == "docs/note.md")
    );

    let commit = |expected_head: Option<String>, token: String| {
        server.git_commit_signed(Parameters(GitCommitParams {
            repo_path: repo_path.clone(),
            expected_head,
            message: "review update".to_owned(),
            documents: vec![CommitDocumentParam {
                path: document_relative.clone(),
                content_token: token,
            }],
        }))
    };

    let error = failure(commit(Some(stale_head.clone()), document_token.clone()));
    assert_eq!(error_code(&error), "stale_head");
    assert_eq!(error["error"]["details"]["operation"], "commit");
    assert_eq!(error["error"]["details"]["expected"], stale_head);
    assert_eq!(error["error"]["details"]["actual"], head);
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), head);

    let error = failure(commit(Some(head.clone()), stale_head.clone()));
    assert_eq!(error_code(&error), "stale_document");
    assert_eq!(error["error"]["details"]["path"], "docs/note.md");
    assert_eq!(error["error"]["details"]["expected"], stale_head);
    assert_eq!(error["error"]["details"]["actual"], document_token);
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), head);

    git_ok(&repo, &["checkout", "-q", "-b", "feature"]);
    let error = failure(commit(Some(head.clone()), document_token.clone()));
    assert_eq!(error_code(&error), "git_error");
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), head);
    let error = failure(server.git_push(Parameters(GitPushParams {
        repo_path: repo_path.clone(),
        expected_head: head.clone(),
        remote: "origin".to_owned(),
    })));
    assert_eq!(error_code(&error), "git_error");
    git_ok(&repo, &["checkout", "-q", "main"]);

    let merge_stale = failure(server.git_fetch_merge(Parameters(GitFetchMergeParams {
        repo_path: repo_path.clone(),
        expected_head: stale_head.clone(),
        remote: "origin".to_owned(),
    })));
    assert_eq!(error_code(&merge_stale), "stale_head");
    assert_eq!(merge_stale["error"]["details"]["operation"], "fetch/merge");
    assert_eq!(merge_stale["error"]["details"]["actual"], head);

    let semantic_stale = failure(server.semantic_merge(Parameters(SemanticMergeParams {
        repo_path: repo_path.clone(),
        expected_head: stale_head.clone(),
        remote: "origin".to_owned(),
        documents: vec![CommitDocumentParam {
            path: document_relative.clone(),
            content_token: document_token.clone(),
        }],
    })));
    assert_eq!(error_code(&semantic_stale), "stale_head");
    assert_eq!(
        semantic_stale["error"]["details"]["operation"],
        "semantic merge"
    );
    assert_eq!(semantic_stale["error"]["details"]["actual"], head);

    let semantic_resolve_stale = failure(server.resolve_semantic_conflicts(Parameters(
        ResolveSemanticConflictsParams {
            repo_path: repo_path.clone(),
            expected_head: stale_head.clone(),
            expected_theirs: "1".repeat(40),
            remote: "origin".to_owned(),
            documents: vec![CommitDocumentParam {
                path: document_relative.clone(),
                content_token: document_token.clone(),
            }],
            plans: BTreeMap::from([(
                document_relative.clone(),
                SemanticConflictPlanParam::default(),
            )]),
        },
    )));
    assert_eq!(error_code(&semantic_resolve_stale), "stale_head");
    assert_eq!(
        semantic_resolve_stale["error"]["details"]["operation"],
        "semantic resolution"
    );

    let push_stale = failure(server.git_push(Parameters(GitPushParams {
        repo_path: repo_path.clone(),
        expected_head: stale_head.clone(),
        remote: "origin".to_owned(),
    })));
    assert_eq!(error_code(&push_stale), "stale_head");
    assert_eq!(push_stale["error"]["details"]["operation"], "push");
    assert_eq!(push_stale["error"]["details"]["actual"], head);

    fs::write(repo.join("dirty.txt"), "uncommitted\n").expect("dirty worktree");
    let dirty_merge = failure(server.git_fetch_merge(Parameters(GitFetchMergeParams {
        repo_path: repo_path.clone(),
        expected_head: head.clone(),
        remote: "origin".to_owned(),
    })));
    assert_eq!(error_code(&dirty_merge), "dirty_worktree");
    assert!(
        dirty_merge["error"]["details"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry == "dirty.txt")
    );
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), head);
    assert!(repo.join("dirty.txt").exists());

    let semantic_dirty = failure(server.semantic_merge(Parameters(SemanticMergeParams {
        repo_path: repo_path.clone(),
        expected_head: head.clone(),
        remote: "origin".to_owned(),
        documents: vec![CommitDocumentParam {
            path: document_relative.clone(),
            content_token: document_token.clone(),
        }],
    })));
    assert_eq!(error_code(&semantic_dirty), "dirty_worktree");
    assert!(
        semantic_dirty["error"]["details"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry == "dirty.txt")
    );

    let not_a_repo = failure(server.git_status(Parameters(GitStatusParams {
        repo_path: path_string(dir.path()),
    })));
    assert_eq!(error_code(&not_a_repo), "git_error");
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

fn init_signed_repo(dir: &TempDir, name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let key = dir.path().join("id_ed25519");
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f", key.to_str().unwrap()])
        .status()
        .expect("ssh-keygen");
    assert!(status.success());
    let public = fs::read_to_string(key.with_extension("pub")).expect("public key");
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

fn mcp_commit(
    server: &TeffMcpServer,
    repo: &Path,
    relative: &str,
    token: &str,
    expected_head: Option<&str>,
    message: &str,
) -> Value {
    success(server.git_commit_signed(Parameters(GitCommitParams {
        repo_path: path_string(repo),
        expected_head: expected_head.map(str::to_owned),
        message: message.to_owned(),
        documents: vec![CommitDocumentParam {
            path: relative.to_owned(),
            content_token: token.to_owned(),
        }],
    })))
}

fn mcp_push(server: &TeffMcpServer, repo: &Path, remote: &str, expected_head: &str) -> Value {
    success(server.git_push(Parameters(GitPushParams {
        repo_path: path_string(repo),
        expected_head: expected_head.to_owned(),
        remote: remote.to_owned(),
    })))
}

fn mcp_edit(
    server: &TeffMcpServer,
    path: &Path,
    token: &str,
    start: usize,
    end: usize,
    replacement: &str,
) -> Value {
    success(server.direct_edit(Parameters(DirectEditParams {
        path: path_string(path),
        content_token: token.to_owned(),
        edits: vec![BodyEditParam {
            start,
            end,
            replacement: replacement.to_owned(),
        }],
    })))
}

#[test]
fn semantic_merge_advances_to_the_remote_commit_without_an_extra_commit() {
    let dir = TempDir::new().unwrap();
    let server = server();
    let (remote, key, allowed) = init_signed_repo(&dir, "remote");
    let path = remote.join("log.md");
    fs::write(&path, "Red bell\n").unwrap();
    let token = token_of(&open(&server, &path));
    let base = mcp_commit(&server, &remote, "log.md", &token, None, "base");
    let base = base["commit"].as_str().unwrap();
    let repo = clone_signed(&dir, &remote, "local", &key, &allowed);
    let edited = mcp_edit(&server, &path, &token, 0, 3, "Blue");
    let updated = token_of(&edited);
    let tip = mcp_commit(&server, &remote, "log.md", &updated, Some(base), "update");
    let tip = tip["commit"].as_str().unwrap();

    let merge = |head: &str, content_token| {
        success(server.semantic_merge(Parameters(SemanticMergeParams {
            repo_path: path_string(&repo),
            expected_head: head.to_owned(),
            remote: "origin".to_owned(),
            documents: vec![CommitDocumentParam {
                path: "log.md".to_owned(),
                content_token,
            }],
        })))
    };
    let result = merge(base, token);
    assert_eq!(result["status"], "fast_forward");
    assert_eq!(result["merge_commit"], tip);
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), tip);
    assert_eq!(fs::read(repo.join("log.md")).unwrap(), b"Blue bell\n");
    assert!(git_ok(&repo, &["status", "--porcelain"]).is_empty());

    let repeated = merge(tip, updated);
    assert_eq!(repeated["status"], "up_to_date");
    assert!(repeated["merge_commit"].is_null());
}

#[test]
fn semantic_conflict_resolution_is_path_keyed_complete_and_atomic() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::create_dir_all(repo.join("docs")).unwrap();
    let a_path = repo.join("docs/a.md");
    let b_path = repo.join("docs/b.md");
    fs::write(&a_path, "base line\nsecond\n").unwrap();
    fs::write(&b_path, "unchanged\n").unwrap();
    let server = server();
    let repo_path = path_string(&repo);

    let a_open = open(&server, &a_path);
    let b_open = open(&server, &b_path);
    let a_base_token = token_of(&a_open);
    let b_base_token = token_of(&b_open);
    let base = success(server.git_commit_signed(Parameters(GitCommitParams {
        repo_path: repo_path.clone(),
        expected_head: None,
        message: "base with both documents".to_owned(),
        documents: vec![
            CommitDocumentParam {
                path: "docs/a.md".to_owned(),
                content_token: a_base_token.clone(),
            },
            CommitDocumentParam {
                path: "docs/b.md".to_owned(),
                content_token: b_base_token.clone(),
            },
        ],
    })));
    let base_commit = base["commit"].as_str().expect("base commit").to_owned();
    let pushed = mcp_push(&server, &repo, "origin", &base_commit);
    assert_eq!(pushed["status"], "new_branch");

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let a_theirs_path = clone.join("docs/a.md");
    let theirs_open = open(&server, &a_theirs_path);
    assert_eq!(token_of(&theirs_open), a_base_token);
    let theirs_edit = mcp_edit(&server, &a_theirs_path, &a_base_token, 0, 4, "theirs");
    let theirs_commit_view = mcp_commit(
        &server,
        &clone,
        "docs/a.md",
        &token_of(&theirs_edit),
        Some(&base_commit),
        "theirs edit",
    );
    let theirs_commit = theirs_commit_view["commit"]
        .as_str()
        .expect("theirs commit")
        .to_owned();
    mcp_push(&server, &clone, "origin", &theirs_commit);

    let ours_edit = mcp_edit(&server, &a_path, &a_base_token, 0, 4, "ours");
    let ours_token = token_of(&ours_edit);
    let ours_commit_view = mcp_commit(
        &server,
        &repo,
        "docs/a.md",
        &ours_token,
        Some(&base_commit),
        "ours edit",
    );
    let ours_commit = ours_commit_view["commit"]
        .as_str()
        .expect("ours commit")
        .to_owned();

    let documents = vec![
        CommitDocumentParam {
            path: "docs/a.md".to_owned(),
            content_token: ours_token.clone(),
        },
        CommitDocumentParam {
            path: "docs/b.md".to_owned(),
            content_token: b_base_token.clone(),
        },
    ];
    let report = success(server.semantic_merge(Parameters(SemanticMergeParams {
        repo_path: repo_path.clone(),
        expected_head: ours_commit.clone(),
        remote: "origin".to_owned(),
        documents: documents.clone(),
    })));
    assert_eq!(report["status"], "conflicts");
    assert!(report["merge_commit"].is_null());
    assert_eq!(report["theirs"], theirs_commit);
    let conflicting = report["conflict_report"]["documents"]
        .as_array()
        .expect("conflict documents");
    assert_eq!(conflicting.len(), 1);
    let conflict = &conflicting[0];
    assert_eq!(conflict["path"], "docs/a.md");
    let body_conflicts = conflict["body"].as_array().expect("body conflicts");
    assert!(!body_conflicts.is_empty());
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), ours_commit);
    assert!(git_ok(&repo, &["status", "--porcelain"]).is_empty());
    assert_ne!(
        git(&repo, &["rev-parse", "--verify", "MERGE_HEAD"])
            .status
            .code(),
        Some(0)
    );
    assert!(
        fs::read_to_string(&a_path)
            .unwrap()
            .starts_with("ours line\nsecond\n")
    );

    let resolve_args = |plans| ResolveSemanticConflictsParams {
        repo_path: repo_path.clone(),
        expected_head: ours_commit.clone(),
        expected_theirs: theirs_commit.clone(),
        remote: "origin".to_owned(),
        documents: documents.clone(),
        plans,
    };

    let complete_plan = SemanticConflictPlanParam {
        body: body_conflicts
            .iter()
            .enumerate()
            .map(|(index, _)| BodyConflictResolutionParam {
                index,
                choice: MergeBodyChoiceParam::Theirs,
            })
            .collect(),
        discussions: conflict["definitions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|definition| DiscussionConflictResolutionParam {
                discussion_id: definition["discussion_id"].as_str().unwrap().to_owned(),
                choice: MergeDiscussionChoiceParam::Ours,
            })
            .collect(),
    };

    let missing_b =
        BTreeMap::from([("docs/a.md".to_owned(), SemanticConflictPlanParam::default())]);
    let error = failure(server.resolve_semantic_conflicts(Parameters(resolve_args(missing_b))));
    assert_eq!(error_code(&error), "invalid_conflict_plan");
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), ours_commit);
    assert!(git_ok(&repo, &["status", "--porcelain"]).is_empty());

    let incomplete = BTreeMap::from([
        ("docs/a.md".to_owned(), SemanticConflictPlanParam::default()),
        ("docs/b.md".to_owned(), SemanticConflictPlanParam::default()),
    ]);
    let error = failure(server.resolve_semantic_conflicts(Parameters(resolve_args(incomplete))));
    assert_eq!(error_code(&error), "invalid_conflict_plan");
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), ours_commit);
    assert!(git_ok(&repo, &["status", "--porcelain"]).is_empty());
    assert!(
        fs::read_to_string(&a_path)
            .unwrap()
            .starts_with("ours line\nsecond\n")
    );

    let mut wrong_theirs = resolve_args(BTreeMap::from([
        ("docs/a.md".to_owned(), complete_plan.clone()),
        ("docs/b.md".to_owned(), SemanticConflictPlanParam::default()),
    ]));
    wrong_theirs.expected_theirs = "2".repeat(40);
    let error = failure(server.resolve_semantic_conflicts(Parameters(wrong_theirs)));
    assert_eq!(error_code(&error), "stale_remote_head");
    assert_eq!(error["error"]["details"]["expected"], "2".repeat(40));
    assert_eq!(error["error"]["details"]["actual"], theirs_commit);
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), ours_commit);
    assert!(git_ok(&repo, &["status", "--porcelain"]).is_empty());
    assert!(
        fs::read_to_string(&a_path)
            .unwrap()
            .starts_with("ours line\nsecond\n")
    );

    let plans = BTreeMap::from([
        ("docs/a.md".to_owned(), complete_plan),
        ("docs/b.md".to_owned(), SemanticConflictPlanParam::default()),
    ]);
    let resolved = success(server.resolve_semantic_conflicts(Parameters(resolve_args(plans))));
    assert_eq!(resolved["status"], "clean");
    let merge_commit = resolved["merge_commit"]
        .as_str()
        .expect("merge commit")
        .to_owned();
    assert_eq!(git_ok(&repo, &["rev-parse", "HEAD"]).trim(), merge_commit);
    let parents = git_ok(&repo, &["rev-list", "--parents", "-n", "1", &merge_commit])
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_eq!(parents, vec![ours_commit.clone(), theirs_commit.clone()]);
    assert!(
        fs::read_to_string(&a_path)
            .unwrap()
            .starts_with("theirs line\nsecond\n")
    );
    assert_eq!(fs::read_to_string(&b_path).unwrap(), "unchanged\n");
    assert!(git_ok(&repo, &["status", "--porcelain"]).is_empty());
    assert!(git(&repo, &["verify-commit", "HEAD"]).status.success());
}

fn corrupt_root(path: &Path, root: &str) {
    let raw = fs::read_to_string(path).expect("read document");
    let corrupted = raw.replacen(
        &format!("root=\"{root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
        1,
    );
    assert_ne!(corrupted, raw, "discussion root must exist");
    fs::write(path, corrupted).expect("write corrupted document");
}

#[test]
fn recover_document_restore_from_commit_returns_receipt() {
    let dir = TempDir::new().expect("tempdir");
    let (repo, _) = init_repo(&dir);
    fs::create_dir_all(repo.join("docs")).unwrap();
    let path = repo.join("docs/doc.md");
    fs::write(&path, "Hello world\n").unwrap();
    let server = server();

    let view = open(&server, &path);
    let view = add_comment(&server, &path, &token_of(&view));
    let base_token = token_of(&view);
    let base_raw = fs::read(&path).expect("base bytes");
    git_ok(&repo, &["add", "docs/doc.md"]);
    git_ok(&repo, &["commit", "-q", "-m", "base document"]);
    let base_commit = git_ok(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    fs::write(&path, MALFORMED_XML).unwrap();
    let corrupt = open(&server, &path);
    assert_eq!(corrupt["valid"], false);
    let recovered = success(server.recover_document(Parameters(RecoverDocumentParams {
        path: path_string(&path),
        content_token: token_of(&corrupt),
        actor: "agent-reviewer".to_owned(),
        reason: "restore last good".to_owned(),
        mode: RecoveryModeParam::RestoreFromCommit {
            commit: base_commit.clone(),
        },
    })));

    assert_eq!(recovered["receipt"]["mode"]["mode"], "restore_from_commit");
    assert_eq!(recovered["receipt"]["mode"]["commit"], base_commit);
    assert_eq!(recovered["receipt"]["target"], base_commit);
    assert_eq!(recovered["receipt"]["actor"], "agent-reviewer");
    assert_eq!(recovered["receipt"]["reason"], "restore last good");
    assert_eq!(
        recovered["receipt"]["remaining_quarantine"]["spans"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(recovered["document"]["valid"], true);
    assert_eq!(recovered["document"]["content_token"], base_token);
    assert_eq!(fs::read(&path).unwrap(), base_raw);
}

#[test]
fn removing_the_last_damaged_discussion_preserves_the_markdown_body() {
    let dir = TempDir::new().unwrap();
    let path = write_document(&dir, "cut.md", "Pilot ship\n");
    let server = server();
    let original = open(&server, &path);
    let view = add_comment(&server, &path, &token_of(&original));
    let target = &view["discussions"][0];
    corrupt_root(&path, target["root"].as_str().unwrap());
    let damaged = open(&server, &path);
    let recovered = success(server.recover_document(Parameters(RecoverDocumentParams {
        path: path_string(&path),
        content_token: token_of(&damaged),
        actor: "Ona Sound".to_owned(),
        reason: "Remove the damaged footnote".to_owned(),
        mode: RecoveryModeParam::RemoveDiscussion {
            discussion_id: target["id"].as_str().unwrap().to_owned(),
        },
    })));
    assert_eq!(recovered["document"]["body"], damaged["body"]);
    assert_eq!(token_of(&recovered["document"]), token_of(&original));
    assert_eq!(fs::read(&path).unwrap(), b"Pilot ship\n");
}

#[test]
fn recover_document_remove_discussion_and_accept_current_bytes_return_receipts() {
    let server = server();

    let dir = TempDir::new().expect("tempdir");
    let path = write_document(&dir, "remove.md", "Hello world\n");
    let view = open(&server, &path);
    let view = add_comment(&server, &path, &token_of(&view));
    let first_id = view["discussions"][0]["id"]
        .as_str()
        .expect("first id")
        .to_owned();
    let view = add_comment_span(&server, &path, &token_of(&view), 6, 11, "Second note");
    let second = view["discussions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|discussion| discussion["id"] != first_id.as_str())
        .expect("second discussion");
    let second_id = second["id"].as_str().unwrap().to_owned();
    let second_root = second["root"].as_str().unwrap().to_owned();
    corrupt_root(&path, &second_root);
    let corrupt = open(&server, &path);
    assert_eq!(corrupt["valid"], false);
    let recovered = success(server.recover_document(Parameters(RecoverDocumentParams {
        path: path_string(&path),
        content_token: token_of(&corrupt),
        actor: "agent-reviewer".to_owned(),
        reason: "remove damaged discussion".to_owned(),
        mode: RecoveryModeParam::RemoveDiscussion {
            discussion_id: second_id.clone(),
        },
    })));
    assert_eq!(recovered["receipt"]["mode"]["mode"], "remove_discussion");
    assert_eq!(recovered["receipt"]["mode"]["discussion_id"], second_id);
    assert_eq!(recovered["receipt"]["target"], second_id);
    assert_eq!(recovered["receipt"]["actor"], "agent-reviewer");
    assert_eq!(recovered["document"]["valid"], true);
    let discussions = recovered["document"]["discussions"].as_array().unwrap();
    assert_eq!(discussions.len(), 1);
    assert_eq!(discussions[0]["id"], first_id);
    assert_eq!(
        recovered["receipt"]["remaining_quarantine"]["spans"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    let dir = TempDir::new().expect("tempdir");
    let path = write_document(&dir, "accept.md", "Hello world\n");
    let view = open(&server, &path);
    let view = add_comment(&server, &path, &token_of(&view));
    let target_id = view["discussions"][0]["id"]
        .as_str()
        .expect("target id")
        .to_owned();
    let target_root = view["discussions"][0]["root"]
        .as_str()
        .expect("target root")
        .to_owned();
    let view = add_comment_span(&server, &path, &token_of(&view), 6, 11, "Second note");
    let other_id = view["discussions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|discussion| discussion["id"] != target_id.as_str())
        .expect("other discussion")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    corrupt_root(&path, &target_root);
    let corrupt = open(&server, &path);
    assert_eq!(corrupt["valid"], false);
    let recovered = success(server.recover_document(Parameters(RecoverDocumentParams {
        path: path_string(&path),
        content_token: token_of(&corrupt),
        actor: "agent-reviewer".to_owned(),
        reason: "accept current bytes".to_owned(),
        mode: RecoveryModeParam::AcceptCurrentBytes {
            discussion_id: target_id.clone(),
        },
    })));
    assert_eq!(recovered["receipt"]["mode"]["mode"], "accept_current_bytes");
    assert_eq!(recovered["receipt"]["mode"]["discussion_id"], target_id);
    assert_eq!(recovered["receipt"]["target"], target_id);
    assert_eq!(recovered["receipt"]["actor"], "agent-reviewer");
    assert_eq!(recovered["document"]["valid"], true);
    let discussions = recovered["document"]["discussions"].as_array().unwrap();
    let target = discussions
        .iter()
        .find(|discussion| discussion["id"] == target_id.as_str())
        .expect("recovered target");
    assert_eq!(target["synced"], true);
    assert!(target["events"].as_array().unwrap().iter().any(|event| {
        event["kind"] == "recover"
            && event["actor"] == "agent-reviewer"
            && event["reason"] == "accept current bytes"
    }));
    assert!(
        discussions
            .iter()
            .any(|discussion| discussion["id"] == other_id.as_str())
    );
    assert_eq!(
        recovered["receipt"]["remaining_quarantine"]["spans"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let raw_after = fs::read_to_string(&path).unwrap();
    assert!(!raw_after.contains("root=\"0000000000000000000000000000000000000000\""));
}

#[test]
fn recover_document_rejects_missing_actor_reason_stale_token_and_malformed_xml() {
    let dir = TempDir::new().expect("tempdir");
    let path = write_document(&dir, "refuse.md", "Hello world\n");
    let server = server();
    let view = open(&server, &path);
    let stale_token = token_of(&view);
    let view = add_comment(&server, &path, &token_of(&view));
    let current_token = token_of(&view);
    let discussion_id = view["discussions"][0]["id"].as_str().unwrap().to_owned();
    let before = fs::read(&path).expect("read before");

    let recover = |token: &str, actor: &str, reason: &str, mode: RecoveryModeParam| {
        server.recover_document(Parameters(RecoverDocumentParams {
            path: path_string(&path),
            content_token: token.to_owned(),
            actor: actor.to_owned(),
            reason: reason.to_owned(),
            mode,
        }))
    };

    let error = failure(recover(
        &current_token,
        "   ",
        "valid reason",
        RecoveryModeParam::RemoveDiscussion {
            discussion_id: discussion_id.clone(),
        },
    ));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(recover(
        &current_token,
        "agent-reviewer",
        "  ",
        RecoveryModeParam::RemoveDiscussion {
            discussion_id: discussion_id.clone(),
        },
    ));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(recover(
        &current_token,
        "agent-reviewer",
        "valid reason",
        RecoveryModeParam::RemoveDiscussion {
            discussion_id: "not-a-uuid".to_owned(),
        },
    ));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(recover(
        &current_token,
        "agent-reviewer",
        "valid reason",
        RecoveryModeParam::RestoreFromCommit {
            commit: "not-a-sha".to_owned(),
        },
    ));
    assert_eq!(error_code(&error), "invalid_input");

    let error = failure(recover(
        &stale_token,
        "agent-reviewer",
        "stale recovery",
        RecoveryModeParam::RemoveDiscussion {
            discussion_id: discussion_id.clone(),
        },
    ));
    assert_eq!(error_code(&error), "stale_content_token");
    assert_eq!(error["error"]["details"]["expected"], stale_token);
    assert_eq!(error["error"]["details"]["actual"], current_token);

    let missing_id = "0190a5e0-0000-7000-8000-0000000000ff".to_owned();
    let error = failure(recover(
        &current_token,
        "agent-reviewer",
        "missing target",
        RecoveryModeParam::RemoveDiscussion {
            discussion_id: missing_id.clone(),
        },
    ));
    assert_eq!(error_code(&error), "recovery_target_not_found");
    assert_eq!(error["error"]["details"]["discussion_id"], missing_id);
    assert_eq!(fs::read(&path).expect("bytes unchanged"), before);

    let malformed_path = dir.path().join("malformed.md");
    fs::write(&malformed_path, MALFORMED_XML).unwrap();
    let malformed_view = open(&server, &malformed_path);
    let malformed_token = token_of(&malformed_view);
    let malformed_id = "0190a5e0-0000-7000-8000-000000000061".to_owned();
    for mode in [
        RecoveryModeParam::AcceptCurrentBytes {
            discussion_id: malformed_id.clone(),
        },
        RecoveryModeParam::RemoveDiscussion {
            discussion_id: malformed_id,
        },
    ] {
        let error = failure(server.recover_document(Parameters(RecoverDocumentParams {
            path: path_string(&malformed_path),
            content_token: malformed_token.clone(),
            actor: "agent-reviewer".to_owned(),
            reason: "recover malformed".to_owned(),
            mode,
        })));
        assert_eq!(error_code(&error), "malformed_xml_recovery");
        assert_eq!(fs::read(&malformed_path).unwrap(), MALFORMED_XML);
    }
}
