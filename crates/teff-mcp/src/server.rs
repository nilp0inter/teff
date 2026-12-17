//! MCP tool handlers backed by the shared `teff-service` boundary.

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use teff_service::{
    AddCommentRequest, AddSuggestionRequest, ApplyAcceptedRequest, BodyConflictResolution,
    BodyEdit, DecideRequest, DirectEditRequest, DiscussionConflictResolution, DocumentToken,
    DocumentView, GitCommitRequest, GitFetchMergeRequest, GitPushRequest, ReattachRequest,
    RecoveryRequest, ReopenRequest, ReplyRequest, ResolveRequest, ResolveSemanticConflictsRequest,
    SemanticConflictPlan, SemanticMergeRequest, SuggestRequest, TeffService,
};

use crate::error::{ToolError, finish};
use crate::params::{
    AddCommentParams, AddSuggestionParams, ApplyAcceptedParams, CheckParams, CommitDocumentParam,
    DecideParams, DirectEditParams, DocumentParams, GitCommitParams, GitFetchMergeParams,
    GitPushParams, GitStatusParams, ReattachParams, RecoverDocumentParams, RecoveryModeParam,
    ReopenParams, ReplyParams, ResolveParams, ResolveSemanticConflictsParams,
    SemanticConflictPlanParam, SemanticMergeParams, SuggestRevisionParams,
};
use crate::validate::{
    absolute_path, parse_content_token, repo_relative_path, validate_actor, validate_commit_sha,
    validate_uuid,
};

/// MCP server exposing Teff operations over stdio.
#[derive(Clone)]
pub struct TeffMcpServer {
    tool_router: ToolRouter<Self>,
}

impl Default for TeffMcpServer {
    fn default() -> Self {
        Self::new()
    }
}

fn document_result(result: Result<DocumentView, ToolError>) -> CallToolResult {
    finish(result)
}

fn parse_document_tokens(
    documents: Vec<CommitDocumentParam>,
) -> Result<Vec<DocumentToken>, ToolError> {
    let mut parsed = Vec::with_capacity(documents.len());
    for (index, document) in documents.into_iter().enumerate() {
        repo_relative_path(&format!("documents[{index}].path"), &document.path)?;
        let content_token = parse_content_token(
            &format!("documents[{index}].content_token"),
            &document.content_token,
        )?;
        parsed.push(DocumentToken {
            path: document.path,
            content_token,
        });
    }
    Ok(parsed)
}

fn parse_semantic_plan(
    label: &str,
    plan: SemanticConflictPlanParam,
) -> Result<SemanticConflictPlan, ToolError> {
    let body = plan
        .body
        .into_iter()
        .map(|resolution| BodyConflictResolution {
            index: resolution.index,
            choice: resolution.choice.into(),
        })
        .collect();
    let mut discussions = Vec::with_capacity(plan.discussions.len());
    for (index, resolution) in plan.discussions.into_iter().enumerate() {
        validate_uuid(
            &format!("{label}.discussions[{index}].discussion_id"),
            &resolution.discussion_id,
        )?;
        discussions.push(DiscussionConflictResolution {
            discussion_id: resolution.discussion_id,
            choice: resolution.choice.into(),
        });
    }
    Ok(SemanticConflictPlan { body, discussions })
}

fn parse_semantic_plans(
    plans: std::collections::BTreeMap<String, SemanticConflictPlanParam>,
) -> Result<std::collections::BTreeMap<String, SemanticConflictPlan>, ToolError> {
    let mut parsed = std::collections::BTreeMap::new();
    for (path, plan) in plans {
        repo_relative_path(&format!("plans[{path}]"), &path)?;
        parsed.insert(
            path.clone(),
            parse_semantic_plan(&format!("plans[{path}]"), plan)?,
        );
    }
    Ok(parsed)
}

#[tool_router(router = tool_router)]
impl TeffMcpServer {
    pub fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }

    /// Check one or more Markdown documents without modifying them.
    #[tool(
        name = "check",
        description = "Run the shared Teff checker on one or more absolute Markdown paths. Read-only.",
        annotations(
            title = "Check documents",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub fn check(&self, Parameters(params): Parameters<CheckParams>) -> CallToolResult {
        let result = (|| -> Result<teff_service::CheckReport, ToolError> {
            if params.paths.is_empty() {
                return Err(ToolError::invalid_input(
                    "paths must contain at least one document path",
                ));
            }
            let mut paths = Vec::with_capacity(params.paths.len());
            for (index, raw) in params.paths.iter().enumerate() {
                paths.push(absolute_path(&format!("paths[{index}]"), raw)?);
            }
            TeffService::check_paths(&paths, params.strict.unwrap_or(false))
                .map_err(ToolError::from)
        })();
        finish(result)
    }

    /// Open a document and return its view and current content token.
    #[tool(
        name = "open",
        description = "Open an absolute Markdown path through the shared service and return its view, discussions, conflicts, and content token.",
        annotations(
            title = "Open document",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub fn open(&self, Parameters(params): Parameters<DocumentParams>) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            TeffService::open_document(path).map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Reload a document and return its fresh view and content token.
    #[tool(
        name = "reload",
        description = "Reload an absolute Markdown path through the shared service, observing external edits and returning the latest content token.",
        annotations(
            title = "Reload document",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub fn reload(&self, Parameters(params): Parameters<DocumentParams>) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            TeffService::reload_document(path).map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Add a comment thread on a body selection.
    #[tool(
        name = "add_comment",
        description = "Add a comment thread anchored to a body byte range. Requires the current content token and a caller-supplied actor attribution label.",
        annotations(
            title = "Add comment",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn add_comment(&self, Parameters(params): Parameters<AddCommentParams>) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            validate_actor(&params.actor)?;
            TeffService::add_comment(
                path,
                &token,
                &AddCommentRequest {
                    actor: params.actor,
                    start: params.start,
                    end: params.end,
                    text: params.text,
                },
            )
            .map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Add a suggestion thread directly on a body selection.
    #[tool(
        name = "add_suggestion",
        description = "Create a new discussion containing a pending suggestion for a body byte range. Requires the current content token and an actor attribution label.",
        annotations(
            title = "Add suggestion",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn add_suggestion(
        &self,
        Parameters(params): Parameters<AddSuggestionParams>,
    ) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            validate_actor(&params.actor)?;
            TeffService::add_suggestion(
                path,
                &token,
                &AddSuggestionRequest {
                    actor: params.actor,
                    start: params.start,
                    end: params.end,
                    replacement: params.replacement,
                    reason: params.reason.unwrap_or_default(),
                    comment: params.comment,
                },
            )
            .map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Reply to an existing discussion.
    #[tool(
        name = "reply",
        description = "Append a reply to an existing discussion. Requires the current content token and an actor attribution label.",
        annotations(
            title = "Reply to discussion",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn reply(&self, Parameters(params): Parameters<ReplyParams>) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            validate_actor(&params.actor)?;
            validate_uuid("discussion_id", &params.discussion_id)?;
            TeffService::reply(
                path,
                &token,
                &ReplyRequest {
                    actor: params.actor,
                    discussion_id: params.discussion_id,
                    body: params.body,
                },
            )
            .map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Propose a new revision within an existing discussion.
    #[tool(
        name = "suggest_revision",
        description = "Add a new proposal version to an existing discussion without applying it. Requires the current content token and an actor attribution label.",
        annotations(
            title = "Suggest revision",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn suggest_revision(
        &self,
        Parameters(params): Parameters<SuggestRevisionParams>,
    ) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            validate_actor(&params.actor)?;
            validate_uuid("discussion_id", &params.discussion_id)?;
            TeffService::suggest(
                path,
                &token,
                &SuggestRequest {
                    actor: params.actor,
                    discussion_id: params.discussion_id,
                    replacement: params.replacement,
                    reason: params.reason.unwrap_or_default(),
                },
            )
            .map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Reattach a desynchronized discussion to a new body selection.
    #[tool(
        name = "reattach",
        description = "Reattach an existing discussion to a new body byte range with an explicit reason. Requires the current content token and an actor attribution label.",
        annotations(
            title = "Reattach discussion",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn reattach(&self, Parameters(params): Parameters<ReattachParams>) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            validate_actor(&params.actor)?;
            validate_uuid("discussion_id", &params.discussion_id)?;
            TeffService::reattach(
                path,
                &token,
                &ReattachRequest {
                    actor: params.actor,
                    discussion_id: params.discussion_id,
                    start: params.start,
                    end: params.end,
                    reason: params.reason,
                },
            )
            .map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Record a decision on an exact proposal version.
    #[tool(
        name = "decide",
        description = "Record accept, reject, or withdraw for an exact proposal version. Requires the current content token and an actor attribution label.",
        annotations(
            title = "Decide on suggestion",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn decide(&self, Parameters(params): Parameters<DecideParams>) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            validate_actor(&params.actor)?;
            validate_uuid("discussion_id", &params.discussion_id)?;
            validate_uuid("version_id", &params.version_id)?;
            let seen_versions = params.seen_versions.unwrap_or_default();
            for (index, version_id) in seen_versions.iter().enumerate() {
                validate_uuid(&format!("seen_versions[{index}]"), version_id)?;
            }
            TeffService::decide(
                path,
                &token,
                &DecideRequest {
                    actor: params.actor,
                    discussion_id: params.discussion_id,
                    version_id: params.version_id,
                    decision: params.decision.into(),
                    seen_versions,
                },
            )
            .map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Resolve a discussion thread.
    #[tool(
        name = "resolve",
        description = "Mark a discussion thread resolved. Requires the current content token and an actor attribution label.",
        annotations(
            title = "Resolve discussion",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn resolve(&self, Parameters(params): Parameters<ResolveParams>) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            validate_actor(&params.actor)?;
            validate_uuid("discussion_id", &params.discussion_id)?;
            TeffService::resolve(
                path,
                &token,
                &ResolveRequest {
                    actor: params.actor,
                    discussion_id: params.discussion_id,
                },
            )
            .map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Reopen a resolved discussion thread with a follow-up message.
    #[tool(
        name = "reopen",
        description = "Reopen a resolved discussion with a follow-up message. Requires the current content token and an actor attribution label.",
        annotations(
            title = "Reopen discussion",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn reopen(&self, Parameters(params): Parameters<ReopenParams>) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            validate_actor(&params.actor)?;
            validate_uuid("discussion_id", &params.discussion_id)?;
            TeffService::reopen(
                path,
                &token,
                &ReopenRequest {
                    actor: params.actor,
                    discussion_id: params.discussion_id,
                    body: params.body,
                },
            )
            .map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Apply the sole accepted suggestion effect for a discussion.
    #[tool(
        name = "apply_accepted",
        description = "Apply the sole accepted effect of a discussion to the Markdown body. Requires the current content token; conflicting or stale acceptances are refused.",
        annotations(
            title = "Apply accepted suggestion",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn apply_accepted(
        &self,
        Parameters(params): Parameters<ApplyAcceptedParams>,
    ) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            validate_uuid("discussion_id", &params.discussion_id)?;
            TeffService::apply_accepted(
                path,
                &token,
                &ApplyAcceptedRequest {
                    discussion_id: params.discussion_id,
                },
            )
            .map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Directly replace body byte ranges.
    #[tool(
        name = "direct_edit",
        description = "Replace UTF-8 body byte ranges using the current content token. Teff moves markers inside each range to the end of the replacement. If a target becomes desynchronized, use reattach.",
        annotations(
            title = "Direct edit body",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn direct_edit(&self, Parameters(params): Parameters<DirectEditParams>) -> CallToolResult {
        let result = (|| -> Result<DocumentView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            let edits = params
                .edits
                .into_iter()
                .map(|edit| BodyEdit {
                    start: edit.start,
                    end: edit.end,
                    replacement: edit.replacement.into_bytes(),
                })
                .collect();
            TeffService::direct_edit(path, &token, &DirectEditRequest { edits })
                .map_err(ToolError::from)
        })();
        document_result(result)
    }

    /// Explicitly recover a corrupted or damaged document.
    #[tool(
        name = "recover_document",
        description = "Explicitly recover a corrupted or damaged document. Requires the current content token, non-empty actor and reason, and one explicit mode: restore_from_commit{commit}, remove_discussion{discussion_id}, or accept_current_bytes{discussion_id}. There is no default mode. Returns the recovered document and a structured receipt.",
        annotations(
            title = "Recover document",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn recover_document(
        &self,
        Parameters(params): Parameters<RecoverDocumentParams>,
    ) -> CallToolResult {
        let result = (|| -> Result<teff_service::RecoveryView, ToolError> {
            let path = absolute_path("path", &params.path)?;
            let token = parse_content_token("content_token", &params.content_token)?;
            validate_actor(&params.actor)?;
            if params.reason.trim().is_empty() {
                return Err(ToolError::invalid_input("reason must be non-empty"));
            }
            match &params.mode {
                RecoveryModeParam::RestoreFromCommit { commit } => {
                    validate_commit_sha("mode.commit", commit)?;
                }
                RecoveryModeParam::RemoveDiscussion { discussion_id }
                | RecoveryModeParam::AcceptCurrentBytes { discussion_id } => {
                    validate_uuid("mode.discussion_id", discussion_id)?;
                }
            }
            let mode = params.mode.into();
            TeffService::recover_document(
                path,
                &token,
                &RecoveryRequest {
                    actor: params.actor,
                    reason: params.reason,
                    mode,
                },
            )
            .map_err(ToolError::from)
        })();
        finish(result)
    }

    /// Read Git repository status.
    #[tool(
        name = "git_status",
        description = "Inspect Git branch, cleanliness, upstream divergence, and pending entries for a repository. Read-only.",
        annotations(
            title = "Git status",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub fn git_status(&self, Parameters(params): Parameters<GitStatusParams>) -> CallToolResult {
        let result = (|| {
            let path = absolute_path("repo_path", &params.repo_path)?;
            TeffService::git_status(path).map_err(ToolError::from)
        })();
        finish(result)
    }

    /// Create a signed commit on main with HEAD and per-document token guards.
    #[tool(
        name = "git_commit_signed",
        description = "Stage the listed repository-relative documents and create a signed commit on main. Requires the expected HEAD commit (null for an unborn branch) and each document's current content token.",
        annotations(
            title = "Create signed commit",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub fn git_commit_signed(
        &self,
        Parameters(params): Parameters<GitCommitParams>,
    ) -> CallToolResult {
        let result = (|| -> Result<teff_service::GitCommitView, ToolError> {
            let repo_path = absolute_path("repo_path", &params.repo_path)?;
            let expected_head = match params.expected_head {
                Some(expected_head) => {
                    validate_commit_sha("expected_head", &expected_head)?;
                    Some(expected_head)
                }
                None => None,
            };
            let documents = parse_document_tokens(params.documents)?;
            TeffService::git_commit_signed(
                repo_path,
                &GitCommitRequest {
                    expected_head,
                    message: params.message,
                    documents,
                },
            )
            .map_err(ToolError::from)
        })();
        finish(result)
    }

    /// Fetch and merge main from a remote with HEAD and clean-worktree guards.
    #[tool(
        name = "git_fetch_merge",
        description = "Fetch main from a remote and merge it on main. Requires the expected HEAD commit and refuses a dirty worktree before fetching.",
        annotations(
            title = "Fetch and merge main",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    pub fn git_fetch_merge(
        &self,
        Parameters(params): Parameters<GitFetchMergeParams>,
    ) -> CallToolResult {
        let result = (|| -> Result<teff_service::GitMergeView, ToolError> {
            let repo_path = absolute_path("repo_path", &params.repo_path)?;
            validate_commit_sha("expected_head", &params.expected_head)?;
            TeffService::git_fetch_merge_main(
                repo_path,
                &GitFetchMergeRequest {
                    expected_head: params.expected_head,
                    remote: params.remote,
                },
            )
            .map_err(ToolError::from)
        })();
        finish(result)
    }

    /// Push main to a remote with a HEAD guard.
    #[tool(
        name = "git_push",
        description = "Push main to a remote. Requires the expected HEAD commit and refuses to push from a non-main branch or during merge conflicts.",
        annotations(
            title = "Push main",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    pub fn git_push(&self, Parameters(params): Parameters<GitPushParams>) -> CallToolResult {
        let result = (|| -> Result<teff_service::GitPushView, ToolError> {
            let repo_path = absolute_path("repo_path", &params.repo_path)?;
            validate_commit_sha("expected_head", &params.expected_head)?;
            TeffService::git_push_main(
                repo_path,
                &GitPushRequest {
                    expected_head: params.expected_head,
                    remote: params.remote,
                },
            )
            .map_err(ToolError::from)
        })();
        finish(result)
    }

    /// Preview or complete a semantic merge of remote main.
    #[tool(
        name = "semantic_merge",
        description = "Fetch main from a remote and semantically three-way merge the listed documents. Requires the expected HEAD, a clean worktree, and each document's current content token. Returns a conflict report instead of committing when manual conflict resolution is needed.",
        annotations(
            title = "Semantic merge remote main",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    pub fn semantic_merge(
        &self,
        Parameters(params): Parameters<SemanticMergeParams>,
    ) -> CallToolResult {
        let result = (|| -> Result<teff_service::SemanticMergeView, ToolError> {
            let repo_path = absolute_path("repo_path", &params.repo_path)?;
            validate_commit_sha("expected_head", &params.expected_head)?;
            let documents = parse_document_tokens(params.documents)?;
            TeffService::semantic_merge(
                repo_path,
                &SemanticMergeRequest {
                    expected_head: params.expected_head,
                    remote: params.remote,
                    documents,
                },
            )
            .map_err(ToolError::from)
        })();
        finish(result)
    }

    /// Apply path-keyed conflict plans and atomically complete a semantic merge.
    #[tool(
        name = "resolve_semantic_conflicts",
        description = "Atomically resolve every reported semantic conflict and complete the merge. Requires expected HEAD, expected_theirs (the conflict report's `theirs`), a clean worktree, each document's current content token, and a complete plans map keyed by repository-relative path. Every listed document needs a plan; conflicts need choices for every reported body hunk and discussion. Incomplete plans or any failure leave the repository unchanged.",
        annotations(
            title = "Resolve semantic conflicts",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    pub fn resolve_semantic_conflicts(
        &self,
        Parameters(params): Parameters<ResolveSemanticConflictsParams>,
    ) -> CallToolResult {
        let result = (|| -> Result<teff_service::SemanticMergeView, ToolError> {
            let repo_path = absolute_path("repo_path", &params.repo_path)?;
            validate_commit_sha("expected_head", &params.expected_head)?;
            validate_commit_sha("expected_theirs", &params.expected_theirs)?;
            let documents = parse_document_tokens(params.documents)?;
            let plans = parse_semantic_plans(params.plans)?;
            TeffService::resolve_semantic_conflicts(
                repo_path,
                &ResolveSemanticConflictsRequest {
                    expected_head: params.expected_head,
                    expected_theirs: params.expected_theirs,
                    remote: params.remote,
                    documents,
                    plans,
                },
            )
            .map_err(ToolError::from)
        })();
        finish(result)
    }
}

#[tool_handler(
    name = "teff-mcp",
    instructions = "Teff review and Git tools backed by the shared Teff service. Document mutations require the latest content token and Git mutations require expected HEAD guards; actor is a caller-supplied attribution label, not an authenticated identity. No separate agent identity or human approval step is required.",
    router = self.tool_router
)]
impl ServerHandler for TeffMcpServer {}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::*;

    fn required_fields(schema: &Value) -> BTreeSet<String> {
        schema["required"]
            .as_array()
            .unwrap_or_else(|| panic!("schema has no required array: {schema}"))
            .iter()
            .map(|value| value.as_str().expect("required field name").to_owned())
            .collect()
    }

    fn required_set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    fn resolve_ref<'a>(root: &'a Value, mut schema: &'a Value) -> &'a Value {
        while let Some(reference) = schema["$ref"].as_str() {
            let pointer = reference.strip_prefix('#').expect("local schema reference");
            schema = root.pointer(pointer).expect("resolvable schema reference");
        }
        schema
    }

    #[test]
    fn tool_inventory_exposes_every_operation() {
        let server = TeffMcpServer::new();
        let tools = server.tool_router.list_all();
        let names = tools
            .iter()
            .map(|tool| tool.name.as_ref())
            .collect::<BTreeSet<_>>();
        let expected = [
            "add_comment",
            "add_suggestion",
            "apply_accepted",
            "check",
            "decide",
            "direct_edit",
            "git_commit_signed",
            "git_fetch_merge",
            "git_push",
            "git_status",
            "open",
            "reattach",
            "recover_document",
            "reload",
            "reopen",
            "reply",
            "resolve",
            "resolve_semantic_conflicts",
            "semantic_merge",
            "suggest_revision",
        ];
        assert_eq!(names, expected.into_iter().collect());
    }

    #[test]
    fn input_schemas_require_tokens_actors_and_head_guards() {
        let server = TeffMcpServer::new();
        let tools = server.tool_router.list_all();
        let schema = |name: &str| {
            tools
                .iter()
                .find(|tool| tool.name == name)
                .unwrap_or_else(|| panic!("missing tool {name}"))
                .schema_as_json_value()
        };

        assert_eq!(required_fields(&schema("open")), required_set(&["path"]));
        assert_eq!(required_fields(&schema("check")), required_set(&["paths"]));
        assert_eq!(
            required_fields(&schema("add_comment")),
            required_set(&["path", "content_token", "actor", "start", "end", "text"])
        );
        assert_eq!(
            required_fields(&schema("add_suggestion")),
            required_set(&[
                "path",
                "content_token",
                "actor",
                "start",
                "end",
                "replacement"
            ])
        );
        for name in [
            "reply",
            "suggest_revision",
            "reattach",
            "decide",
            "resolve",
            "reopen",
            "apply_accepted",
            "direct_edit",
        ] {
            let required = required_fields(&schema(name));
            assert!(required.contains("content_token"), "{name}");
            assert!(required.contains("path"), "{name}");
        }
        for name in [
            "reply",
            "suggest_revision",
            "reattach",
            "decide",
            "resolve",
            "reopen",
        ] {
            assert!(
                required_fields(&schema(name)).contains("actor"),
                "{name} must require actor"
            );
        }

        let commit = schema("git_commit_signed");
        assert_eq!(
            required_fields(&commit),
            required_set(&["repo_path", "message", "documents"])
        );
        let document_schema = resolve_ref(&commit, &commit["properties"]["documents"]["items"]);
        assert_eq!(
            required_fields(document_schema),
            required_set(&["path", "content_token"])
        );
        for name in ["git_fetch_merge", "git_push"] {
            assert_eq!(
                required_fields(&schema(name)),
                required_set(&["repo_path", "expected_head", "remote"])
            );
        }

        let recover = schema("recover_document");
        assert_eq!(
            required_fields(&recover),
            required_set(&["path", "content_token", "actor", "reason", "mode"])
        );
        let recover_mode = resolve_ref(&recover, &recover["properties"]["mode"]);
        assert!(recover_mode.get("default").is_none(), "{recover_mode}");
        let variants = recover_mode["oneOf"]
            .as_array()
            .or_else(|| recover_mode["anyOf"].as_array())
            .unwrap_or_else(|| panic!("mode schema has no variants: {recover_mode}"));
        assert_eq!(variants.len(), 3, "{recover_mode}");

        let semantic_merge = schema("semantic_merge");
        assert_eq!(
            required_fields(&semantic_merge),
            required_set(&["repo_path", "expected_head", "remote", "documents"])
        );
        let semantic_document = resolve_ref(
            &semantic_merge,
            &semantic_merge["properties"]["documents"]["items"],
        );
        assert_eq!(
            required_fields(semantic_document),
            required_set(&["path", "content_token"])
        );
        let resolve_semantic = schema("resolve_semantic_conflicts");
        assert_eq!(
            required_fields(&resolve_semantic),
            required_set(&[
                "repo_path",
                "expected_head",
                "expected_theirs",
                "remote",
                "documents",
                "plans"
            ])
        );
        let plans = resolve_ref(&resolve_semantic, &resolve_semantic["properties"]["plans"]);
        assert_eq!(plans["type"], "object");
        let plan = resolve_ref(&resolve_semantic, &plans["additionalProperties"]);
        assert!(plan["properties"]["body"].is_object());
        assert!(plan["properties"]["discussions"].is_object());

        for name in ["check", "open", "reload", "git_status"] {
            let tool = tools.iter().find(|tool| tool.name == name).unwrap();
            let annotations = tool.annotations.as_ref().expect("annotations");
            assert_eq!(annotations.read_only_hint, Some(true), "{name}");
            assert_eq!(annotations.open_world_hint, Some(false), "{name}");
        }
    }

    #[test]
    fn recover_document_requires_explicit_mode() {
        let mut params = serde_json::json!({
            "path": "/tmp/doc.md",
            "content_token": "0".repeat(40),
            "actor": "agent-reviewer",
            "reason": "repair"
        });
        assert!(
            serde_json::from_value::<RecoverDocumentParams>(params.clone()).is_err(),
            "mode must not default"
        );

        params["mode"] = serde_json::json!({
            "mode": "restore_from_commit",
            "commit": "0".repeat(40)
        });
        let parsed: RecoverDocumentParams =
            serde_json::from_value(params.clone()).expect("restore mode");
        assert!(matches!(
            parsed.mode,
            RecoveryModeParam::RestoreFromCommit { .. }
        ));

        params["mode"] = serde_json::json!({
            "mode": "remove_discussion",
            "discussion_id": "0190a5e0-0000-7000-8000-0000000000a1"
        });
        let parsed: RecoverDocumentParams =
            serde_json::from_value(params.clone()).expect("remove mode");
        assert!(matches!(
            parsed.mode,
            RecoveryModeParam::RemoveDiscussion { .. }
        ));

        params["mode"] = serde_json::json!({
            "mode": "accept_current_bytes",
            "discussion_id": "0190a5e0-0000-7000-8000-0000000000a1"
        });
        let parsed: RecoverDocumentParams = serde_json::from_value(params).expect("accept mode");
        assert!(matches!(
            parsed.mode,
            RecoveryModeParam::AcceptCurrentBytes { .. }
        ));
    }
}
