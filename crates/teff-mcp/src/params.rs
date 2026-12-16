//! Schemars-derived input models for MCP tools.

use std::collections::BTreeMap;

use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use teff_service::{DecisionChoice, MergeBodyChoice, MergeDiscussionChoice, RecoveryMode};

/// Parameters for read-only document checks.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct CheckParams {
    /// Absolute paths of Markdown documents to check.
    pub paths: Vec<String>,
    /// Treat desynchronized targets as validation failures.
    #[serde(default)]
    pub strict: Option<bool>,
}

/// Parameters identifying a single document.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct DocumentParams {
    /// Absolute path of the Markdown document.
    pub path: String,
}

/// Parameters for reading Git repository status.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct GitStatusParams {
    /// Absolute path to any location inside the Git repository.
    pub repo_path: String,
}

/// A repository-relative document path paired with its expected content token.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CommitDocumentParam {
    /// Normalized repository-relative path of the document to stage.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
}

/// Parameters for creating a signed commit on the main branch.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct GitCommitParams {
    /// Absolute path to any location inside the Git repository.
    pub repo_path: String,
    /// Expected HEAD commit SHA; null or omitted means an unborn branch.
    #[serde(default)]
    pub expected_head: Option<String>,
    /// Commit message.
    pub message: String,
    /// Documents to stage, each guarded by its current content token.
    pub documents: Vec<CommitDocumentParam>,
}

/// Parameters for fetching and merging main from a remote.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct GitFetchMergeParams {
    /// Absolute path to any location inside the Git repository.
    pub repo_path: String,
    /// Expected HEAD commit SHA before fetching.
    pub expected_head: String,
    /// Git remote name to fetch and merge from.
    pub remote: String,
}

/// Parameters for pushing main to a remote.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct GitPushParams {
    /// Absolute path to any location inside the Git repository.
    pub repo_path: String,
    /// Expected HEAD commit SHA before pushing.
    pub expected_head: String,
    /// Git remote name to push to.
    pub remote: String,
}

/// Parameters for previewing or completing a semantic merge of remote main.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SemanticMergeParams {
    /// Absolute path to any location inside the Git repository.
    pub repo_path: String,
    /// Expected HEAD commit SHA before fetching.
    pub expected_head: String,
    /// Git remote name to fetch and merge from.
    pub remote: String,
    /// Documents to merge, each guarded by its current content token.
    pub documents: Vec<CommitDocumentParam>,
}

/// Choice for resolving one semantic body conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MergeBodyChoiceParam {
    Base,
    Ours,
    Theirs,
    Delete,
}

impl From<MergeBodyChoiceParam> for MergeBodyChoice {
    fn from(choice: MergeBodyChoiceParam) -> Self {
        match choice {
            MergeBodyChoiceParam::Base => Self::Base,
            MergeBodyChoiceParam::Ours => Self::Ours,
            MergeBodyChoiceParam::Theirs => Self::Theirs,
            MergeBodyChoiceParam::Delete => Self::Delete,
        }
    }
}

/// Choice for resolving one semantic discussion conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MergeDiscussionChoiceParam {
    Base,
    Ours,
    Theirs,
    Delete,
}

impl From<MergeDiscussionChoiceParam> for MergeDiscussionChoice {
    fn from(choice: MergeDiscussionChoiceParam) -> Self {
        match choice {
            MergeDiscussionChoiceParam::Base => Self::Base,
            MergeDiscussionChoiceParam::Ours => Self::Ours,
            MergeDiscussionChoiceParam::Theirs => Self::Theirs,
            MergeDiscussionChoiceParam::Delete => Self::Delete,
        }
    }
}

/// Resolution for one semantic body conflict hunk.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct BodyConflictResolutionParam {
    /// Zero-based conflict hunk index from the reported conflict.
    pub index: usize,
    /// Side of the conflict to keep.
    pub choice: MergeBodyChoiceParam,
}

/// Resolution for one semantic discussion conflict.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct DiscussionConflictResolutionParam {
    /// Canonical lowercase UUIDv7 of the conflicting discussion.
    pub discussion_id: String,
    /// Side of the conflict to keep.
    pub choice: MergeDiscussionChoiceParam,
}

/// Complete plan for resolving every reported semantic conflict.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct SemanticConflictPlanParam {
    /// Choices for every body conflict hunk, keyed by hunk index.
    #[serde(default)]
    pub body: Vec<BodyConflictResolutionParam>,
    /// Choices for every conflicting discussion.
    #[serde(default)]
    pub discussions: Vec<DiscussionConflictResolutionParam>,
}

/// Parameters for applying a semantic conflict plan and completing the merge.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ResolveSemanticConflictsParams {
    /// Absolute path to any location inside the Git repository.
    pub repo_path: String,
    /// Expected HEAD commit SHA before fetching.
    pub expected_head: String,
    /// Expected remote merge target SHA from the conflict report's `theirs` field.
    pub expected_theirs: String,
    /// Git remote name to fetch and merge from.
    pub remote: String,
    /// Documents being merged, each guarded by its current content token.
    pub documents: Vec<CommitDocumentParam>,
    /// Complete conflict plans keyed by repository-relative document path.
    /// Every listed document needs an entry; conflicting documents need choices
    /// for every reported body hunk and discussion.
    pub plans: BTreeMap<String, SemanticConflictPlanParam>,
}

/// Parameters for adding a comment thread to a body selection.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddCommentParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
    /// Caller-supplied attribution label for the author.
    pub actor: String,
    /// Inclusive start byte offset in the document body.
    pub start: usize,
    /// Exclusive end byte offset in the document body.
    pub end: usize,
    /// Comment text.
    pub text: String,
}

/// Parameters for adding a new suggestion thread directly on a body selection.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddSuggestionParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
    /// Caller-supplied attribution label for the author.
    pub actor: String,
    /// Inclusive start byte offset of the selection being replaced.
    pub start: usize,
    /// Exclusive end byte offset of the selection being replaced.
    pub end: usize,
    /// Replacement Markdown text.
    pub replacement: String,
    /// Optional rationale for the suggestion.
    #[serde(default)]
    pub reason: Option<String>,
    /// Optional opening comment shown with the suggestion.
    #[serde(default)]
    pub comment: Option<String>,
}

/// Parameters for replying to an existing discussion.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReplyParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
    /// Caller-supplied attribution label for the author.
    pub actor: String,
    /// Canonical lowercase UUIDv7 of the discussion.
    pub discussion_id: String,
    /// Reply text.
    pub body: String,
}

/// Parameters for proposing a new revision within an existing discussion.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SuggestRevisionParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
    /// Caller-supplied attribution label for the author.
    pub actor: String,
    /// Canonical lowercase UUIDv7 of the discussion.
    pub discussion_id: String,
    /// Replacement Markdown text for the proposal.
    pub replacement: String,
    /// Optional rationale for the revision.
    #[serde(default)]
    pub reason: Option<String>,
}

/// Parameters for reattaching a desynchronized discussion to a new body selection.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReattachParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
    /// Caller-supplied attribution label for the author.
    pub actor: String,
    /// Canonical lowercase UUIDv7 of the discussion.
    pub discussion_id: String,
    /// Inclusive start byte offset of the new selection.
    pub start: usize,
    /// Exclusive end byte offset of the new selection.
    pub end: usize,
    /// Explicit reason for reattaching the discussion.
    pub reason: String,
}

/// Suggestion decision choices accepted by MCP tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecisionParam {
    Accept,
    Reject,
    Withdraw,
}

impl From<DecisionParam> for DecisionChoice {
    fn from(decision: DecisionParam) -> Self {
        match decision {
            DecisionParam::Accept => Self::Accept,
            DecisionParam::Reject => Self::Reject,
            DecisionParam::Withdraw => Self::Withdraw,
        }
    }
}

/// Parameters for recording a decision on an exact proposal version.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct DecideParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
    /// Caller-supplied attribution label for the author.
    pub actor: String,
    /// Canonical lowercase UUIDv7 of the discussion.
    pub discussion_id: String,
    /// Canonical lowercase UUIDv7 of the exact proposal version being decided.
    pub version_id: String,
    /// Decision to record.
    pub decision: DecisionParam,
    /// Canonical lowercase UUIDv7 versions already seen by the decider.
    #[serde(default)]
    pub seen_versions: Option<Vec<String>>,
}

/// Parameters for resolving a discussion thread.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ResolveParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
    /// Caller-supplied attribution label for the author.
    pub actor: String,
    /// Canonical lowercase UUIDv7 of the discussion.
    pub discussion_id: String,
}

/// Parameters for reopening a resolved discussion thread.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReopenParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
    /// Caller-supplied attribution label for the author.
    pub actor: String,
    /// Canonical lowercase UUIDv7 of the discussion.
    pub discussion_id: String,
    /// Follow-up text explaining the reopen.
    pub body: String,
}

/// Parameters for applying a sole accepted suggestion effect.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ApplyAcceptedParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
    /// Canonical lowercase UUIDv7 of the discussion whose accepted effect is applied.
    pub discussion_id: String,
}

/// A direct replacement of a body byte range.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct BodyEditParam {
    /// Inclusive start byte offset in the document body.
    pub start: usize,
    /// Exclusive end byte offset in the document body.
    pub end: usize,
    /// Replacement UTF-8 Markdown text.
    pub replacement: String,
}

/// Parameters for directly editing the Markdown body.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct DirectEditParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened or mutated document view.
    pub content_token: String,
    /// Non-overlapping replacements to apply.
    pub edits: Vec<BodyEditParam>,
}

/// Explicit recovery mode; there is no default mode.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RecoveryModeParam {
    /// Restore the document bytes from a full lowercase commit SHA.
    RestoreFromCommit {
        /// Full 40-character lowercase hexadecimal Git commit SHA.
        commit: String,
    },
    /// Remove one damaged discussion and its marker/metadata.
    RemoveDiscussion {
        /// Canonical lowercase UUIDv7 of the damaged discussion.
        discussion_id: String,
    },
    /// Accept the current bytes of one damaged discussion and append an audit event.
    AcceptCurrentBytes {
        /// Canonical lowercase UUIDv7 of the damaged discussion.
        discussion_id: String,
    },
}

impl From<RecoveryModeParam> for RecoveryMode {
    fn from(mode: RecoveryModeParam) -> Self {
        match mode {
            RecoveryModeParam::RestoreFromCommit { commit } => Self::RestoreFromCommit { commit },
            RecoveryModeParam::RemoveDiscussion { discussion_id } => {
                Self::RemoveDiscussion { discussion_id }
            }
            RecoveryModeParam::AcceptCurrentBytes { discussion_id } => {
                Self::AcceptCurrentBytes { discussion_id }
            }
        }
    }
}

/// Parameters for explicit recovery of a corrupted or damaged document.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecoverDocumentParams {
    /// Absolute path of the Markdown document.
    pub path: String,
    /// Content token from the latest opened document view.
    pub content_token: String,
    /// Non-empty caller-supplied attribution label for the recovery receipt.
    pub actor: String,
    /// Non-empty explanation recorded in the recovery receipt and audit event.
    pub reason: String,
    /// Explicit recovery mode; omitting it is invalid.
    pub mode: RecoveryModeParam,
}
