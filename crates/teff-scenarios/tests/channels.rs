mod common;

use common::compare::{assert_domain_pair, comment_comparison};

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use proptest::prelude::*;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use serde_json::Value;
use teff_desktop_lib::CommandError;
use teff_mcp::{
    AddCommentParams, ApplyAcceptedParams, BodyEditParam, CommitDocumentParam, DecideParams,
    DecisionParam, DirectEditParams, DocumentParams, GitCommitParams, RecoverDocumentParams,
    RecoveryModeParam, ReplyParams, TeffMcpServer,
};
use teff_service::{
    AddCommentRequest, ApplyAcceptedRequest, BodyEdit, CheckReport, ContentToken, DecideRequest,
    DecisionChoice, DirectEditRequest, DocumentToken, DocumentView, GitCommitRequest, RecoveryMode,
    RecoveryRequest, RecoveryView, ReplyRequest, ServiceError, TeffService,
};
use tempfile::{TempDir, tempdir};

const ACTOR: &str = "recovery-agent";
const REASON: &str = "recover the selected damage";
const AMBIGUOUS_ID: &str = "0190a5e0-0000-7000-8000-000000000071";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Channel {
    Service,
    Mcp,
    Desktop,
}

#[derive(Debug)]
struct Refusal {
    code: String,
    message: String,
    envelope: Value,
}

fn service_refusal(error: ServiceError) -> Refusal {
    Refusal {
        code: error.code().to_owned(),
        message: error.to_string(),
        envelope: Value::Null,
    }
}

fn desktop_refusal(error: CommandError) -> Refusal {
    let envelope = serde_json::to_value(&error).expect("serialize desktop error");
    Refusal {
        code: error.code,
        message: error.message,
        envelope,
    }
}

fn mcp_refusal(result: CallToolResult) -> Refusal {
    assert_eq!(result.is_error, Some(true), "expected an MCP tool error");
    let envelope = result
        .structured_content
        .expect("structured MCP error content");
    let code = envelope["error"]["code"]
        .as_str()
        .expect("MCP error code")
        .to_owned();
    let message = envelope["error"]["message"]
        .as_str()
        .expect("MCP error message")
        .to_owned();
    Refusal {
        code,
        message,
        envelope,
    }
}

fn assert_adapter_error_shape(error: &Refusal, channel: Channel) {
    match channel {
        Channel::Service => assert!(error.envelope.is_null()),
        Channel::Mcp => {
            assert!(error.envelope.get("error").is_some());
            assert!(error.envelope["error"]["code"].is_string());
            assert!(error.envelope["error"]["message"].is_string());
            assert!(error.envelope.get("code").is_none());
        }
        Channel::Desktop => {
            assert!(error.envelope.get("code").is_some());
            assert!(error.envelope.get("message").is_some());
            assert!(error.envelope.get("error").is_none());
        }
    }
}

fn mcp_document(result: CallToolResult) -> Result<DocumentView, Refusal> {
    if result.is_error == Some(true) {
        return Err(mcp_refusal(result));
    }
    let value = result
        .structured_content
        .expect("structured document content");
    Ok(serde_json::from_value(value).expect("document view"))
}

fn mcp_recovery(result: CallToolResult) -> Result<RecoveryView, Refusal> {
    if result.is_error == Some(true) {
        return Err(mcp_refusal(result));
    }
    let value = result
        .structured_content
        .expect("structured recovery content");
    Ok(serde_json::from_value(value).expect("recovery view"))
}

fn mcp_commit(result: CallToolResult) -> Result<String, Refusal> {
    if result.is_error == Some(true) {
        return Err(mcp_refusal(result));
    }
    let value = result
        .structured_content
        .expect("structured commit content");
    Ok(value["commit"].as_str().expect("commit SHA").to_owned())
}

struct Side {
    channel: Channel,
    _temp: TempDir,
    repo: PathBuf,
    path: PathBuf,
    head: Option<String>,
}

impl Side {
    fn new(channel: Channel, bytes: &[u8]) -> Self {
        let temp = tempdir().expect("tempdir");
        let (repo, _key, _allowed) = common::init_signed_repo(&temp, "repo");
        let path = repo.join("docs/doc.md");
        fs::create_dir_all(path.parent().expect("document parent")).expect("document directory");
        fs::write(&path, bytes).expect("write document");
        Self {
            channel,
            _temp: temp,
            repo,
            path,
            head: None,
        }
    }

    fn path_text(&self) -> String {
        self.path.to_str().expect("UTF-8 path").to_owned()
    }

    fn repo_text(&self) -> String {
        self.repo.to_str().expect("UTF-8 repo path").to_owned()
    }

    fn open(&self, server: &TeffMcpServer) -> Result<DocumentView, Refusal> {
        match self.channel {
            Channel::Service => TeffService::open_document(&self.path).map_err(service_refusal),
            Channel::Mcp => mcp_document(server.open(Parameters(DocumentParams {
                path: self.path_text(),
            }))),
            Channel::Desktop => {
                teff_desktop_lib::open_document(self.path_text()).map_err(desktop_refusal)
            }
        }
    }

    fn add_comment(
        &self,
        server: &TeffMcpServer,
        token: &ContentToken,
        request: &AddCommentRequest,
    ) -> Result<DocumentView, Refusal> {
        match self.channel {
            Channel::Service => {
                TeffService::add_comment(&self.path, token, request).map_err(service_refusal)
            }
            Channel::Mcp => mcp_document(server.add_comment(Parameters(AddCommentParams {
                path: self.path_text(),
                content_token: token.as_str().to_owned(),
                actor: request.actor.clone(),
                start: request.start,
                end: request.end,
                text: request.text.clone(),
            }))),
            Channel::Desktop => {
                teff_desktop_lib::add_comment(self.path_text(), token.clone(), request.clone())
                    .map_err(desktop_refusal)
            }
        }
    }

    fn reply(
        &self,
        server: &TeffMcpServer,
        token: &ContentToken,
        request: &ReplyRequest,
    ) -> Result<DocumentView, Refusal> {
        match self.channel {
            Channel::Service => {
                TeffService::reply(&self.path, token, request).map_err(service_refusal)
            }
            Channel::Mcp => mcp_document(server.reply(Parameters(ReplyParams {
                path: self.path_text(),
                content_token: token.as_str().to_owned(),
                actor: request.actor.clone(),
                discussion_id: request.discussion_id.clone(),
                body: request.body.clone(),
            }))),
            Channel::Desktop => {
                teff_desktop_lib::reply(self.path_text(), token.clone(), request.clone())
                    .map_err(desktop_refusal)
            }
        }
    }

    fn decide(
        &self,
        server: &TeffMcpServer,
        token: &ContentToken,
        request: &DecideRequest,
    ) -> Result<DocumentView, Refusal> {
        match self.channel {
            Channel::Service => {
                TeffService::decide(&self.path, token, request).map_err(service_refusal)
            }
            Channel::Mcp => mcp_document(server.decide(Parameters(DecideParams {
                path: self.path_text(),
                content_token: token.as_str().to_owned(),
                actor: request.actor.clone(),
                discussion_id: request.discussion_id.clone(),
                version_id: request.version_id.clone(),
                decision: match request.decision {
                    DecisionChoice::Accept => DecisionParam::Accept,
                    DecisionChoice::Reject => DecisionParam::Reject,
                    DecisionChoice::Withdraw => DecisionParam::Withdraw,
                },
                seen_versions: Some(request.seen_versions.clone()),
            }))),
            Channel::Desktop => {
                teff_desktop_lib::decide(self.path_text(), token.clone(), request.clone())
                    .map_err(desktop_refusal)
            }
        }
    }

    fn apply_accepted(
        &self,
        server: &TeffMcpServer,
        token: &ContentToken,
        request: &ApplyAcceptedRequest,
    ) -> Result<DocumentView, Refusal> {
        match self.channel {
            Channel::Service => {
                TeffService::apply_accepted(&self.path, token, request).map_err(service_refusal)
            }
            Channel::Mcp => mcp_document(server.apply_accepted(Parameters(ApplyAcceptedParams {
                path: self.path_text(),
                content_token: token.as_str().to_owned(),
                discussion_id: request.discussion_id.clone(),
            }))),
            Channel::Desktop => {
                teff_desktop_lib::apply_accepted(self.path_text(), token.clone(), request.clone())
                    .map_err(desktop_refusal)
            }
        }
    }

    fn direct_edit(
        &self,
        server: &TeffMcpServer,
        token: &ContentToken,
        request: &DirectEditRequest,
    ) -> Result<DocumentView, Refusal> {
        match self.channel {
            Channel::Service => {
                TeffService::direct_edit(&self.path, token, request).map_err(service_refusal)
            }
            Channel::Mcp => {
                let edits = request
                    .edits
                    .iter()
                    .map(|edit| BodyEditParam {
                        start: edit.start,
                        end: edit.end,
                        replacement: String::from_utf8(edit.replacement.clone())
                            .expect("UTF-8 MCP body edit"),
                    })
                    .collect();
                mcp_document(server.direct_edit(Parameters(DirectEditParams {
                    path: self.path_text(),
                    content_token: token.as_str().to_owned(),
                    edits,
                })))
            }
            // The desktop command intentionally uses desktop_direct_edit.
            Channel::Desktop => {
                teff_desktop_lib::direct_edit(self.path_text(), token.clone(), request.clone())
                    .map_err(desktop_refusal)
            }
        }
    }

    fn recover(
        &self,
        server: &TeffMcpServer,
        token: &ContentToken,
        request: &RecoveryRequest,
    ) -> Result<RecoveryView, Refusal> {
        match self.channel {
            Channel::Service => {
                TeffService::recover_document(&self.path, token, request).map_err(service_refusal)
            }
            Channel::Mcp => {
                let mode = match &request.mode {
                    RecoveryMode::RestoreFromCommit { commit } => {
                        RecoveryModeParam::RestoreFromCommit {
                            commit: commit.clone(),
                        }
                    }
                    RecoveryMode::RemoveDiscussion { discussion_id } => {
                        RecoveryModeParam::RemoveDiscussion {
                            discussion_id: discussion_id.clone(),
                        }
                    }
                    RecoveryMode::AcceptCurrentBytes { discussion_id } => {
                        RecoveryModeParam::AcceptCurrentBytes {
                            discussion_id: discussion_id.clone(),
                        }
                    }
                };
                mcp_recovery(server.recover_document(Parameters(RecoverDocumentParams {
                    path: self.path_text(),
                    content_token: token.as_str().to_owned(),
                    actor: request.actor.clone(),
                    reason: request.reason.clone(),
                    mode,
                })))
            }
            Channel::Desktop => {
                teff_desktop_lib::recover_document(self.path_text(), token.clone(), request.clone())
                    .map_err(desktop_refusal)
            }
        }
    }

    fn commit(&self, server: &TeffMcpServer, token: &ContentToken) -> Result<String, Refusal> {
        let request = GitCommitRequest {
            expected_head: self.head.clone(),
            message: "paired channel commit".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: token.clone(),
            }],
        };
        match self.channel {
            Channel::Service => TeffService::git_commit_signed(&self.repo, &request)
                .map(|view| view.commit)
                .map_err(service_refusal),
            Channel::Mcp => {
                let documents = request
                    .documents
                    .iter()
                    .map(|document| CommitDocumentParam {
                        path: document.path.clone(),
                        content_token: document.content_token.as_str().to_owned(),
                    })
                    .collect();
                mcp_commit(server.git_commit_signed(Parameters(GitCommitParams {
                    repo_path: self.repo_text(),
                    expected_head: request.expected_head.clone(),
                    message: request.message.clone(),
                    documents,
                })))
            }
            Channel::Desktop => {
                teff_desktop_lib::git_commit_signed(self.repo_text(), request.clone())
                    .map(|view| view.commit)
                    .map_err(desktop_refusal)
            }
        }
    }
}

fn unwrap_document(result: Result<DocumentView, Refusal>) -> DocumentView {
    match result {
        Ok(view) => view,
        Err(error) => panic!("document command refused: {error:?}"),
    }
}

fn unwrap_recovery(result: Result<RecoveryView, Refusal>) -> RecoveryView {
    match result {
        Ok(view) => view,
        Err(error) => panic!("recovery command refused: {error:?}"),
    }
}

fn document_pair(
    mcp: Result<DocumentView, Refusal>,
    desktop: Result<DocumentView, Refusal>,
) -> (DocumentView, DocumentView) {
    match (mcp, desktop) {
        (Ok(mcp), Ok(desktop)) => (mcp, desktop),
        (Err(mcp), Err(desktop)) => {
            panic!("both channels refused: {mcp:?} / {desktop:?}")
        }
        (Ok(_), Err(error)) => panic!("MCP succeeded but desktop refused: {error:?}"),
        (Err(error), Ok(_)) => panic!("MCP refused but desktop succeeded: {error:?}"),
    }
}

fn refusal_pair(
    mcp: Result<DocumentView, Refusal>,
    desktop: Result<DocumentView, Refusal>,
) -> (Refusal, Refusal) {
    match (mcp, desktop) {
        (Err(mcp), Err(desktop)) => {
            assert_adapter_error_shape(&mcp, Channel::Mcp);
            assert_adapter_error_shape(&desktop, Channel::Desktop);
            (mcp, desktop)
        }
        (Ok(_), Err(error)) => panic!("MCP succeeded but desktop refused: {error:?}"),
        (Err(error), Ok(_)) => panic!("MCP refused but desktop succeeded: {error:?}"),
        (Ok(_), Ok(_)) => panic!("both channels unexpectedly succeeded"),
    }
}

fn expect_recovery_refusal(result: Result<RecoveryView, Refusal>, expected_code: &str) -> Refusal {
    match result {
        Err(error) => {
            assert_eq!(error.code, expected_code);
            error
        }
        Ok(_) => panic!("recovery unexpectedly succeeded"),
    }
}

fn assert_commit_pair(
    mcp: &mut Side,
    desktop: &mut Side,
    server: &TeffMcpServer,
    mcp_token: &ContentToken,
    desktop_token: &ContentToken,
    expect_success: bool,
) -> Option<(Refusal, Refusal)> {
    let mcp_head = mcp.head.clone();
    let desktop_head = desktop.head.clone();
    let mcp_result = mcp.commit(server, mcp_token);
    let desktop_result = desktop.commit(server, desktop_token);
    match (mcp_result, desktop_result) {
        (Ok(mcp_commit), Ok(desktop_commit)) => {
            assert!(expect_success, "both commits unexpectedly succeeded");
            assert!(!mcp_commit.is_empty());
            assert!(!desktop_commit.is_empty());
            mcp.head = Some(mcp_commit);
            desktop.head = Some(desktop_commit);
            None
        }
        (Err(mcp_error), Err(desktop_error)) => {
            assert!(!expect_success, "both commits were refused");
            assert_eq!(mcp_error.code, desktop_error.code);
            assert!(!mcp_error.message.is_empty());
            assert!(!desktop_error.message.is_empty());
            assert_adapter_error_shape(&mcp_error, Channel::Mcp);
            assert_adapter_error_shape(&desktop_error, Channel::Desktop);
            assert_eq!(mcp.head, mcp_head);
            assert_eq!(desktop.head, desktop_head);
            Some((mcp_error, desktop_error))
        }
        (Ok(_), Err(error)) => panic!("MCP committed but desktop refused: {error:?}"),
        (Err(error), Ok(_)) => panic!("MCP refused but desktop committed: {error:?}"),
    }
}

#[test]
fn a25_paired_comment_reply_accept_and_apply_match_domain_state() {
    let server = TeffMcpServer::new();
    let mut mcp = Side::new(Channel::Mcp, common::VALID);
    let mut desktop = Side::new(Channel::Desktop, common::VALID);
    let (mcp_initial, desktop_initial) = document_pair(mcp.open(&server), desktop.open(&server));
    let target = mcp_initial
        .discussions
        .iter()
        .find(|discussion| !discussion.proposals.is_empty())
        .expect("proposal target");
    let target_id = target.id.clone();
    let version_id = target.proposals[0].version.id.clone();

    let comment = AddCommentRequest {
        actor: "paired-author".to_owned(),
        start: 0,
        end: 1,
        text: "Paired comment".to_owned(),
    };
    let (mcp_comment, desktop_comment) = document_pair(
        mcp.add_comment(&server, &mcp_initial.content_token, &comment),
        desktop.add_comment(&server, &desktop_initial.content_token, &comment),
    );
    let mut comparison = comment_comparison(&mcp_initial, &mcp_comment, &desktop_comment);
    assert_domain_pair(&mcp_comment, &desktop_comment, &comparison);
    let _ = assert_commit_pair(
        &mut mcp,
        &mut desktop,
        &server,
        &mcp_comment.content_token,
        &desktop_comment.content_token,
        true,
    );

    let reply = ReplyRequest {
        actor: "paired-replier".to_owned(),
        discussion_id: target_id.clone(),
        body: "Paired reply".to_owned(),
    };
    let (mcp_reply, desktop_reply) = document_pair(
        mcp.reply(&server, &mcp_comment.content_token, &reply),
        desktop.reply(&server, &desktop_comment.content_token, &reply),
    );
    comparison.dynamic_roots.insert(target_id.clone());
    assert_domain_pair(&mcp_reply, &desktop_reply, &comparison);
    let _ = assert_commit_pair(
        &mut mcp,
        &mut desktop,
        &server,
        &mcp_reply.content_token,
        &desktop_reply.content_token,
        true,
    );

    let accept = DecideRequest {
        actor: "paired-decider".to_owned(),
        discussion_id: target_id.clone(),
        version_id,
        decision: DecisionChoice::Accept,
        seen_versions: Vec::new(),
    };
    let (mcp_accept, desktop_accept) = document_pair(
        mcp.decide(&server, &mcp_reply.content_token, &accept),
        desktop.decide(&server, &desktop_reply.content_token, &accept),
    );
    assert_domain_pair(&mcp_accept, &desktop_accept, &comparison);
    let _ = assert_commit_pair(
        &mut mcp,
        &mut desktop,
        &server,
        &mcp_accept.content_token,
        &desktop_accept.content_token,
        true,
    );

    let apply = ApplyAcceptedRequest {
        discussion_id: target_id,
    };
    let (mcp_apply, desktop_apply) = document_pair(
        mcp.apply_accepted(&server, &mcp_accept.content_token, &apply),
        desktop.apply_accepted(&server, &desktop_accept.content_token, &apply),
    );
    assert_domain_pair(&mcp_apply, &desktop_apply, &comparison);
    assert_ne!(mcp_apply.body, mcp_initial.body);
    let _ = assert_commit_pair(
        &mut mcp,
        &mut desktop,
        &server,
        &mcp_apply.content_token,
        &desktop_apply.content_token,
        true,
    );
}

#[test]
fn a25_paired_stale_revision_and_corrupt_target_refusals_match() {
    let server = TeffMcpServer::new();
    let mut mcp = Side::new(Channel::Mcp, common::VALID);
    let mut desktop = Side::new(Channel::Desktop, common::VALID);
    let (mcp_initial, desktop_initial) = document_pair(mcp.open(&server), desktop.open(&server));
    let discussion_id = mcp_initial.discussions[0].id.clone();
    let stale_mcp = mcp_initial.content_token.clone();
    let stale_desktop = desktop_initial.content_token.clone();
    let reply = ReplyRequest {
        actor: "paired-replier".to_owned(),
        discussion_id,
        body: "current revision".to_owned(),
    };
    let (mcp_current, desktop_current) = document_pair(
        mcp.reply(&server, &stale_mcp, &reply),
        desktop.reply(&server, &stale_desktop, &reply),
    );
    let mcp_before = fs::read(&mcp.path).expect("read MCP document");
    let desktop_before = fs::read(&desktop.path).expect("read desktop document");
    let stale_reply = ReplyRequest {
        body: "stale revision".to_owned(),
        ..reply
    };
    let (mcp_error, desktop_error) = refusal_pair(
        mcp.reply(&server, &stale_mcp, &stale_reply),
        desktop.reply(&server, &stale_desktop, &stale_reply),
    );
    assert_eq!(mcp_error.code, "stale_content_token");
    assert_eq!(desktop_error.code, "stale_content_token");
    assert_eq!(fs::read(&mcp.path).unwrap(), mcp_before);
    assert_eq!(fs::read(&desktop.path).unwrap(), desktop_before);
    let stale_commit = assert_commit_pair(
        &mut mcp,
        &mut desktop,
        &server,
        &stale_mcp,
        &stale_desktop,
        false,
    )
    .expect("stale commit refusal");
    assert_eq!(stale_commit.0.code, "stale_document");
    assert_eq!(stale_commit.1.code, "stale_document");
    let _ = assert_commit_pair(
        &mut mcp,
        &mut desktop,
        &server,
        &mcp_current.content_token,
        &desktop_current.content_token,
        true,
    );

    let mut corrupt_mcp = Side::new(Channel::Mcp, common::ROOT_MISMATCH);
    let mut corrupt_desktop = Side::new(Channel::Desktop, common::ROOT_MISMATCH);
    let (mcp_corrupt, desktop_corrupt) =
        document_pair(corrupt_mcp.open(&server), corrupt_desktop.open(&server));
    let corrupt_id = mcp_corrupt.discussions[0].id.clone();
    let corrupt_before_mcp = fs::read(&corrupt_mcp.path).unwrap();
    let corrupt_before_desktop = fs::read(&corrupt_desktop.path).unwrap();
    let corrupt_reply = ReplyRequest {
        actor: ACTOR.to_owned(),
        discussion_id: corrupt_id.clone(),
        body: "must be refused".to_owned(),
    };
    let (mcp_error, desktop_error) = refusal_pair(
        corrupt_mcp.reply(&server, &mcp_corrupt.content_token, &corrupt_reply),
        corrupt_desktop.reply(&server, &desktop_corrupt.content_token, &corrupt_reply),
    );
    assert_eq!(mcp_error.code, "domain_refusal");
    assert_eq!(desktop_error.code, "domain_refusal");
    assert_eq!(mcp_error.message, desktop_error.message);
    let apply = ApplyAcceptedRequest {
        discussion_id: corrupt_id,
    };
    let (mcp_error, desktop_error) = refusal_pair(
        corrupt_mcp.apply_accepted(&server, &mcp_corrupt.content_token, &apply),
        corrupt_desktop.apply_accepted(&server, &desktop_corrupt.content_token, &apply),
    );
    assert_eq!(mcp_error.code, "domain_refusal");
    assert_eq!(desktop_error.code, "domain_refusal");
    assert_eq!(fs::read(&corrupt_mcp.path).unwrap(), corrupt_before_mcp);
    assert_eq!(
        fs::read(&corrupt_desktop.path).unwrap(),
        corrupt_before_desktop
    );
    let commit = assert_commit_pair(
        &mut corrupt_mcp,
        &mut corrupt_desktop,
        &server,
        &mcp_corrupt.content_token,
        &desktop_corrupt.content_token,
        false,
    )
    .expect("corrupt commit refusal");
    assert_eq!(commit.0.code, "validation_error");
    assert_eq!(commit.1.code, "validation_error");
}

#[test]
fn a25_direct_edit_channels_keep_their_documented_anchor_difference() {
    let server = TeffMcpServer::new();
    let mcp = Side::new(Channel::Mcp, b"Hello world\n");
    let desktop = Side::new(Channel::Desktop, b"Hello world\n");
    let (mcp_initial, desktop_initial) = document_pair(mcp.open(&server), desktop.open(&server));
    let comment = AddCommentRequest {
        actor: "anchor-author".to_owned(),
        start: 0,
        end: 5,
        text: "Anchor note".to_owned(),
    };
    let (mcp_comment, desktop_comment) = document_pair(
        mcp.add_comment(&server, &mcp_initial.content_token, &comment),
        desktop.add_comment(&server, &desktop_initial.content_token, &comment),
    );
    let initial_ids: BTreeSet<&str> = mcp_initial
        .discussions
        .iter()
        .map(|discussion| discussion.id.as_str())
        .collect();
    let mcp_new = mcp_comment
        .discussions
        .iter()
        .find(|discussion| !initial_ids.contains(discussion.id.as_str()))
        .expect("MCP comment");
    let desktop_new = desktop_comment
        .discussions
        .iter()
        .find(|discussion| !initial_ids.contains(discussion.id.as_str()))
        .expect("desktop comment");
    let mcp_id = mcp_new.id.clone();
    let desktop_id = desktop_new.id.clone();
    let edit = DirectEditRequest {
        edits: vec![BodyEdit {
            start: 2,
            end: 3,
            replacement: b"LL".to_vec(),
        }],
    };
    let mcp_edited = unwrap_document(mcp.direct_edit(&server, &mcp_comment.content_token, &edit));
    let desktop_edited =
        unwrap_document(desktop.direct_edit(&server, &desktop_comment.content_token, &edit));
    assert_eq!(mcp_edited.body, desktop_edited.body);
    let mcp_discussion = mcp_edited
        .discussions
        .iter()
        .find(|discussion| discussion.id == mcp_id)
        .expect("MCP discussion");
    let desktop_discussion = desktop_edited
        .discussions
        .iter()
        .find(|discussion| discussion.id == desktop_id)
        .expect("desktop discussion");
    assert!(!mcp_discussion.synced);
    assert_eq!(mcp_discussion.health, "desync");
    assert!(desktop_discussion.synced);
    assert_eq!(desktop_discussion.health, "clean");
}

fn one_comment_document() -> (Vec<u8>, String) {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("doc.md");
    fs::write(&path, b"Hello world\n").expect("write fixture");
    let view = TeffService::open_document(&path).expect("open fixture");
    let view = TeffService::add_comment(
        &path,
        &view.content_token,
        &AddCommentRequest {
            actor: "fixture".to_owned(),
            start: 0,
            end: 5,
            text: "Fixture note".to_owned(),
        },
    )
    .expect("comment fixture");
    let id = view.discussions[0].id.clone();
    let raw = fs::read(&path).expect("read fixture");
    (raw, id)
}

fn two_comment_document() -> (Vec<u8>, String, String, String, String) {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("doc.md");
    fs::write(&path, b"aa bb cc\n").expect("write fixture");
    let view = TeffService::open_document(&path).expect("open fixture");
    let view = TeffService::add_comment(
        &path,
        &view.content_token,
        &AddCommentRequest {
            actor: "fixture".to_owned(),
            start: 0,
            end: 2,
            text: "First note".to_owned(),
        },
    )
    .expect("first comment");
    let target = view.discussions[0].id.clone();
    let target_root = view.discussions[0].root.clone().expect("first root");
    let view = TeffService::add_comment(
        &path,
        &view.content_token,
        &AddCommentRequest {
            actor: "fixture".to_owned(),
            start: 6,
            end: 8,
            text: "Second note".to_owned(),
        },
    )
    .expect("second comment");
    let remaining = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != target)
        .expect("remaining discussion");
    let remaining_id = remaining.id.clone();
    let remaining_root = remaining.root.clone().expect("remaining root");
    let raw = fs::read(&path).expect("read fixture");
    (raw, target, remaining_id, target_root, remaining_root)
}

fn corrupt_root_bytes(raw: &[u8], root: &str) -> Vec<u8> {
    let text = String::from_utf8(raw.to_vec()).expect("UTF-8 fixture");
    let corrupted = text.replacen(
        &format!("root=\"{root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
        1,
    );
    assert_ne!(corrupted, text, "root must occur in fixture");
    corrupted.into_bytes()
}

fn assert_recovery_receipt(
    recovery: &RecoveryView,
    mode: &RecoveryMode,
    target: &str,
    actor: &str,
    reason: &str,
    remaining: Option<&str>,
) {
    let receipt = &recovery.receipt;
    assert_eq!(&receipt.mode, mode);
    assert_eq!(receipt.target.as_str(), target);
    assert_eq!(receipt.actor.as_str(), actor);
    assert_eq!(receipt.reason.as_str(), reason);
    assert_eq!(&receipt.remaining_quarantine, &recovery.document.quarantine);
    if let Some(remaining) = remaining {
        assert!(!receipt.remaining_quarantine.spans.is_empty());
        assert!(
            receipt
                .remaining_quarantine
                .affected_discussions
                .iter()
                .any(|id| id.as_str() == remaining)
        );
        assert!(receipt.remaining_quarantine.commit_blocked);
    } else {
        assert!(receipt.remaining_quarantine.spans.is_empty());
    }
}

#[test]
fn a27_recovery_receipt_preserves_quarantine_after_two_corruptions() {
    let (raw, target, remaining, target_root, remaining_root) = two_comment_document();
    let corrupted = corrupt_root_bytes(&raw, &target_root);
    let corrupted = corrupt_root_bytes(&corrupted, &remaining_root);
    let server = TeffMcpServer::new();
    let mode = RecoveryMode::AcceptCurrentBytes {
        discussion_id: target.clone(),
    };
    let request = RecoveryRequest {
        actor: ACTOR.to_owned(),
        reason: REASON.to_owned(),
        mode: mode.clone(),
    };
    let mut recovered = Vec::new();
    for channel in [Channel::Service, Channel::Mcp, Channel::Desktop] {
        let side = Side::new(channel, &corrupted);
        let view = unwrap_document(side.open(&server));
        let expected_body = view.body.clone();
        let recovery = unwrap_recovery(side.recover(&server, &view.content_token, &request));
        assert_recovery_receipt(
            &recovery,
            &mode,
            &target,
            ACTOR,
            REASON,
            Some(remaining.as_str()),
        );
        assert_eq!(&recovery.document.body, &expected_body);
        let target_view = recovery
            .document
            .discussions
            .iter()
            .find(|discussion| discussion.id == target)
            .expect("recovered target");
        assert_eq!(&target_view.root, &target_view.computed_root);
        assert!(target_view.synced);
        let audit = target_view
            .events
            .iter()
            .find(|event| event.kind == "recover")
            .expect("recovery audit event");
        assert_eq!(audit.actor.as_deref(), Some(ACTOR));
        assert_eq!(audit.reason.as_deref(), Some(REASON));
        let remaining_view = recovery
            .document
            .discussions
            .iter()
            .find(|discussion| discussion.id == remaining)
            .expect("remaining corrupt discussion");
        assert_ne!(&remaining_view.root, &remaining_view.computed_root);
        recovered.push(recovery);
    }
    let first = &recovered[0];
    for other in &recovered[1..] {
        assert_eq!(&first.receipt.mode, &other.receipt.mode);
        assert_eq!(&first.receipt.target, &other.receipt.target);
        assert_eq!(&first.receipt.actor, &other.receipt.actor);
        assert_eq!(&first.receipt.reason, &other.receipt.reason);
        assert_eq!(
            &first.receipt.remaining_quarantine,
            &other.receipt.remaining_quarantine
        );
        assert_eq!(&first.document.body, &other.document.body);
    }
}

#[test]
fn a28_ambiguous_boundaries_refuse_recovery_without_repair() {
    let server = TeffMcpServer::new();
    for channel in [Channel::Service, Channel::Mcp, Channel::Desktop] {
        let side = Side::new(channel, common::AMBIGUOUS);
        let view = unwrap_document(side.open(&server));
        let before = fs::read(&side.path).expect("read ambiguous document");
        for mode in [
            RecoveryMode::RemoveDiscussion {
                discussion_id: AMBIGUOUS_ID.to_owned(),
            },
            RecoveryMode::AcceptCurrentBytes {
                discussion_id: AMBIGUOUS_ID.to_owned(),
            },
        ] {
            let request = RecoveryRequest {
                actor: ACTOR.to_owned(),
                reason: REASON.to_owned(),
                mode,
            };
            let error = expect_recovery_refusal(
                side.recover(&server, &view.content_token, &request),
                "invalid_recovery_request",
            );
            assert_adapter_error_shape(&error, channel);
            assert_eq!(fs::read(&side.path).unwrap(), before);
            let after = unwrap_document(side.open(&server));
            assert_eq!(&after.quarantine, &view.quarantine);
            assert_eq!(&after.diagnostics, &view.diagnostics);
        }
    }
}

#[test]
fn a28_intact_root_accept_is_refused_without_repair() {
    let (raw, discussion_id) = one_comment_document();
    let server = TeffMcpServer::new();
    for channel in [Channel::Service, Channel::Mcp, Channel::Desktop] {
        let side = Side::new(channel, &raw);
        let view = unwrap_document(side.open(&server));
        let before = fs::read(&side.path).expect("read intact document");
        let request = RecoveryRequest {
            actor: ACTOR.to_owned(),
            reason: REASON.to_owned(),
            mode: RecoveryMode::AcceptCurrentBytes {
                discussion_id: discussion_id.clone(),
            },
        };
        let error = expect_recovery_refusal(
            side.recover(&server, &view.content_token, &request),
            "invalid_recovery_request",
        );
        assert_adapter_error_shape(&error, channel);
        assert_eq!(fs::read(&side.path).unwrap(), before);
        let after = unwrap_document(side.open(&server));
        assert_eq!(&after.quarantine, &view.quarantine);
    }
}

#[test]
fn a28_invalid_historical_restore_is_refused_by_all_channels() {
    let server = TeffMcpServer::new();
    for channel in [Channel::Service, Channel::Mcp, Channel::Desktop] {
        let mut side = Side::new(channel, b"base\n");
        fs::write(&side.path, common::MALFORMED_XML).expect("write invalid history");
        common::git_ok(&side.repo, &["add", "docs/doc.md"]);
        common::git_ok(
            &side.repo,
            &["commit", "-q", "-m", "invalid historical bytes"],
        );
        let historical = common::head(&side.repo);
        side.head = Some(historical.clone());
        fs::write(&side.path, common::ROOT_MISMATCH).expect("write current damage");
        let view = unwrap_document(side.open(&server));
        let before = fs::read(&side.path).expect("read current document");
        let request = RecoveryRequest {
            actor: ACTOR.to_owned(),
            reason: REASON.to_owned(),
            mode: RecoveryMode::RestoreFromCommit { commit: historical },
        };
        let error = expect_recovery_refusal(
            side.recover(&server, &view.content_token, &request),
            "invalid_restore_target",
        );
        assert_adapter_error_shape(&error, channel);
        assert_eq!(fs::read(&side.path).unwrap(), before);
        let after = unwrap_document(side.open(&server));
        assert_eq!(&after.quarantine, &view.quarantine);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputKind {
    Valid,
    Alias,
    Invalid,
    Missing,
    Stale,
}

fn input_kind() -> impl Strategy<Value = InputKind> {
    prop_oneof![
        Just(InputKind::Valid),
        Just(InputKind::Alias),
        Just(InputKind::Invalid),
        Just(InputKind::Missing),
        Just(InputKind::Stale),
    ]
}

fn expected_status(kind: InputKind, strict: bool) -> &'static str {
    match kind {
        InputKind::Valid | InputKind::Alias => "ok",
        InputKind::Invalid => "invalid",
        InputKind::Missing => "unreadable",
        InputKind::Stale if strict => "invalid",
        InputKind::Stale => "ok",
    }
}

fn expected_code(kinds: &[InputKind], strict: bool) -> u8 {
    if kinds.contains(&InputKind::Missing) {
        2
    } else if kinds.contains(&InputKind::Invalid) || (strict && kinds.contains(&InputKind::Stale)) {
        1
    } else {
        0
    }
}

fn assert_report_order(report: &CheckReport, paths: &[PathBuf], kinds: &[InputKind], strict: bool) {
    assert_eq!(report.files.len(), paths.len());
    for ((file, path), kind) in report.files.iter().zip(paths).zip(kinds) {
        assert_eq!(file.path, path.display().to_string());
        assert_eq!(file.status, expected_status(*kind, strict));
    }
    assert_eq!(report.code, expected_code(kinds, strict));
}

#[derive(Debug)]
struct EntrySnapshot {
    is_dir: bool,
    bytes: Option<Vec<u8>>,
    len: u64,
    readonly: bool,
    modified: Option<SystemTime>,
}

fn entry_snapshot(path: &Path) -> EntrySnapshot {
    let metadata = fs::metadata(path).expect("metadata");
    let is_dir = metadata.is_dir();
    EntrySnapshot {
        is_dir,
        bytes: if is_dir {
            None
        } else {
            Some(fs::read(path).expect("read snapshot file"))
        },
        len: metadata.len(),
        readonly: metadata.permissions().readonly(),
        modified: metadata.modified().ok(),
    }
}

fn assert_snapshots_equal(
    left: &BTreeMap<String, EntrySnapshot>,
    right: &BTreeMap<String, EntrySnapshot>,
) {
    assert_eq!(left.len(), right.len());
    for (name, left_entry) in left {
        let right_entry = right.get(name).expect("same directory entries");
        assert_eq!(left_entry.is_dir, right_entry.is_dir, "{name}");
        assert_eq!(&left_entry.bytes, &right_entry.bytes, "{name}");
        assert_eq!(left_entry.len, right_entry.len, "{name}");
        assert_eq!(left_entry.readonly, right_entry.readonly, "{name}");
        assert_eq!(&left_entry.modified, &right_entry.modified, "{name}");
    }
}

fn snapshot_tree(root: &Path) -> BTreeMap<String, EntrySnapshot> {
    fn visit(root: &Path, directory: &Path, entries: &mut BTreeMap<String, EntrySnapshot>) {
        for entry in fs::read_dir(directory).expect("read directory") {
            let entry = entry.expect("directory entry");
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .expect("relative entry")
                .to_string_lossy()
                .into_owned();
            entries.insert(relative, entry_snapshot(&path));
            if path.is_dir() {
                visit(root, &path, entries);
            }
        }
    }
    let mut entries = BTreeMap::new();
    visit(root, root, &mut entries);
    entries
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 12,
        ..ProptestConfig::default()
    }    )]
    #[test]
    fn generated_checks_are_read_only_and_preserve_input_order(
        extra in prop::collection::vec(input_kind(), 0..=6)
    ) {
        let dir = tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).expect("repository directory");
        common::git_ok(&repo, &["init", "-q", "-b", "main"]);
        common::git_ok(&repo, &["config", "user.name", "Scenario"]);
        common::git_ok(&repo, &["config", "user.email", "scenario@example.com"]);
        common::git_ok(&repo, &["config", "commit.gpgSign", "false"]);
        let docs = repo.join("docs");
        fs::create_dir_all(docs.join("sub")).expect("alias directory");
        let valid = docs.join("valid.md");
        let invalid = docs.join("invalid.md");
        let stale = docs.join("stale.md");
        fs::write(&valid, b"plain markdown\n").expect("write valid file");
        fs::write(&invalid, common::ROOT_MISMATCH).expect("write invalid file");
        fs::write(&stale, common::STALE_TARGET).expect("write stale file");
        common::git_ok(&repo, &["add", "docs"]);
        common::git_ok(&repo, &["commit", "-q", "-m", "snapshot"]);
        let head_before = common::head(&repo);
        let alias = docs.join("sub/../valid.md");
        let missing = docs.join("missing.md");
        let mut inputs = extra;
        inputs.extend([
            InputKind::Valid,
            InputKind::Alias,
            InputKind::Invalid,
            InputKind::Invalid,
            InputKind::Missing,
            InputKind::Stale,
        ]);
        let paths: Vec<PathBuf> = inputs
            .iter()
            .map(|kind| match kind {
                InputKind::Valid => valid.clone(),
                InputKind::Alias => alias.clone(),
                InputKind::Invalid => invalid.clone(),
                InputKind::Missing => missing.clone(),
                InputKind::Stale => stale.clone(),
            })
            .collect();
        let before = snapshot_tree(&docs);
        for strict in [false, true] {
            let report = TeffService::check_paths(&paths, strict).expect("check paths");
            assert_report_order(&report, &paths, &inputs, strict);
            let reversed_paths: Vec<PathBuf> = paths.iter().rev().cloned().collect();
            let reversed_inputs: Vec<InputKind> = inputs.iter().rev().copied().collect();
            let reversed = TeffService::check_paths(&reversed_paths, strict)
                .expect("check reversed paths");
            assert_report_order(&reversed, &reversed_paths, &reversed_inputs, strict);
        }
        assert_snapshots_equal(&before, &snapshot_tree(&docs));
        assert_eq!(head_before, common::head(&repo));
    }
}
