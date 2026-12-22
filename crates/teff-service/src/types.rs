//! Serializable request/response models shared by CLI, MCP, and desktop UI.

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;
use std::fmt;

/// Optimistic concurrency token: lowercase SHA-1 of the exact raw file bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ContentToken(pub String);

impl ContentToken {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let digest = Sha1::digest(bytes);
        let mut hex = String::with_capacity(40);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{byte:02x}");
        }
        Self(hex)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ContentToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpanView {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticView {
    pub kind: String,
    pub severity: String,
    pub span: Option<SpanView>,
    pub discussion_id: Option<String>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuarantineSpanView {
    pub span: SpanView,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuarantineView {
    pub affected_discussions: Vec<String>,
    pub commit_blocked: bool,
    pub ordinary_writes_disabled: bool,
    pub preserved_raw_document: bool,
    pub spans: Vec<QuarantineSpanView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorView {
    pub marker_endpoint: usize,
    pub byte_length: usize,
    pub expected_sha1: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalVersionView {
    pub id: String,
    pub thread: String,
    pub revision: u64,
    pub occurrence: String,
    pub anchor: AnchorView,
    pub effect: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttributeView {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventView {
    pub id: String,
    pub kind: String,
    pub actor: Option<String>,
    pub text: Option<String>,
    pub reason: Option<String>,
    pub version: Option<ProposalVersionView>,
    pub decision: Option<String>,
    pub seen_replies: Vec<String>,
    pub seen_versions: Vec<String>,
    pub attributes: Vec<AttributeView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalView {
    pub version: ProposalVersionView,
    pub verdict: String,
    pub superseded: bool,
    pub rejected: bool,
    pub accept_contributors: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictEffectView {
    pub effect: String,
    pub contributors: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictView {
    pub occurrence: String,
    pub effects: Vec<ConflictEffectView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionView {
    pub id: String,
    pub occurrence: String,
    pub summary: String,
    pub anchor: AnchorView,
    pub actual_sha1: Option<String>,
    pub synced: bool,
    pub health: String,
    pub root: Option<String>,
    pub computed_root: Option<String>,
    pub marker_span: Option<SpanView>,
    pub definition_span: Option<SpanView>,
    pub unresolved: bool,
    pub thread_status: String,
    pub events: Vec<EventView>,
    pub proposals: Vec<ProposalView>,
    pub conflict: Option<ConflictView>,
    pub opaque_quarantined: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentView {
    pub path: String,
    pub content_token: ContentToken,
    pub revision: u64,
    pub raw_bytes: usize,
    pub body: String,
    pub public_markdown: String,
    pub valid: bool,
    pub has_stale: bool,
    pub ambiguous: bool,
    pub structure_ok: bool,
    pub outcome: String,
    pub quarantine: QuarantineView,
    pub diagnostics: Vec<DiagnosticView>,
    pub discussions: Vec<DiscussionView>,
    pub conflicts: Vec<ConflictView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCheckView {
    pub path: String,
    pub readable: bool,
    pub status: String,
    pub code: u8,
    pub content_token: Option<ContentToken>,
    pub valid: bool,
    pub has_stale: bool,
    pub diagnostics: Vec<DiagnosticView>,
    pub discussions: Vec<DiscussionSummaryView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionSummaryView {
    pub id: String,
    pub occurrence: String,
    pub health: String,
    pub synced: bool,
    pub root_valid: bool,
    pub thread_status: String,
    pub unresolved: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    pub strict: bool,
    pub status: String,
    pub code: u8,
    pub files: Vec<FileCheckView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatusEntryView {
    pub path: String,
    pub original_path: Option<String>,
    pub kind: String,
    pub index_status: Option<String>,
    pub worktree_status: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatusView {
    pub on_main: bool,
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub detached: bool,
    pub clean: bool,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub entries: Vec<GitStatusEntryView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitCommitView {
    pub commit: String,
    pub branch: String,
    pub staged_paths: Vec<String>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentToken {
    pub path: String,
    pub content_token: ContentToken,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RecoveryMode {
    RestoreFromCommit { commit: String },
    RemoveDiscussion { discussion_id: String },
    AcceptCurrentBytes { discussion_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryRequest {
    pub actor: String,
    pub reason: String,
    pub mode: RecoveryMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryReceipt {
    pub mode: RecoveryMode,
    pub target: String,
    pub actor: String,
    pub reason: String,
    pub remaining_quarantine: QuarantineView,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryView {
    pub document: DocumentView,
    pub receipt: RecoveryReceipt,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SemanticMergeRequest {
    pub expected_head: String,
    pub remote: String,
    pub documents: Vec<DocumentToken>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResolveSemanticConflictsRequest {
    pub expected_head: String,
    pub expected_theirs: String,
    pub remote: String,
    pub documents: Vec<DocumentToken>,
    pub plans: BTreeMap<String, SemanticConflictPlan>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeBodyChoice {
    Base,
    Ours,
    Theirs,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeDiscussionChoice {
    Base,
    Ours,
    Theirs,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyConflictResolution {
    pub index: usize,
    pub choice: MergeBodyChoice,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionConflictResolution {
    pub discussion_id: String,
    pub choice: MergeDiscussionChoice,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticConflictPlan {
    pub body: Vec<BodyConflictResolution>,
    pub discussions: Vec<DiscussionConflictResolution>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticAnchorIdentityView {
    pub occurrence: String,
    pub byte_length: usize,
    pub expected_sha1: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyConflictView {
    pub base: String,
    pub ours: String,
    pub theirs: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiscussionConflictKindView {
    AnchorOccurrence {
        base: Option<SemanticAnchorIdentityView>,
        ours: SemanticAnchorIdentityView,
        theirs: SemanticAnchorIdentityView,
    },
    Summary {
        base: Option<String>,
        ours: String,
        theirs: String,
    },
    EventIdCollision {
        event_id: String,
        ours: Vec<AttributeView>,
        theirs: Vec<AttributeView>,
    },
    EventIdAcrossDiscussions {
        event_id: String,
        first_discussion: String,
        second_discussion: String,
    },
    DeleteVsModify,
    CleanupVsReply,
    MarkerAssociation {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionConflictView {
    pub discussion_id: String,
    pub kind: DiscussionConflictKindView,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentConflictReportView {
    pub path: String,
    pub body: Vec<BodyConflictView>,
    pub definitions: Vec<DiscussionConflictView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticConflictReportView {
    pub documents: Vec<DocumentConflictReportView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticDocumentMergeView {
    pub path: String,
    pub status: String,
    pub merged: Option<Vec<u8>>,
    pub conflict_report: Option<DocumentConflictReportView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticMergeView {
    pub status: String,
    pub ours: String,
    pub base: String,
    pub theirs: String,
    pub merge_commit: Option<String>,
    pub parents: Vec<String>,
    pub documents: Vec<SemanticDocumentMergeView>,
    pub conflict_report: Option<SemanticConflictReportView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitCommitRequest {
    /// Expected current HEAD commit; `None` means an unborn branch.
    pub expected_head: Option<String>,
    pub message: String,
    pub documents: Vec<DocumentToken>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitPushRequest {
    pub expected_head: String,
    pub remote: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitFetchMergeRequest {
    pub expected_head: String,
    pub remote: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitPushView {
    pub remote: String,
    pub refspec: String,
    pub status: String,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitConflictView {
    pub path: String,
    pub stages: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitMergeView {
    pub outcome: String,
    pub commit: Option<String>,
    pub previous: Option<String>,
    pub target: Option<String>,
    pub conflicts: Vec<GitConflictView>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionChoice {
    Accept,
    Reject,
    Withdraw,
}

impl DecisionChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Reject => "reject",
            Self::Withdraw => "withdraw",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AddCommentRequest {
    pub actor: String,
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReplyRequest {
    pub actor: String,
    pub discussion_id: String,
    pub body: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReopenRequest {
    pub actor: String,
    pub discussion_id: String,
    pub body: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResolveRequest {
    pub actor: String,
    pub discussion_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SuggestRequest {
    pub actor: String,
    pub discussion_id: String,
    pub replacement: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AddSuggestionRequest {
    pub actor: String,
    pub start: usize,
    pub end: usize,
    pub replacement: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReattachRequest {
    pub actor: String,
    pub discussion_id: String,
    pub start: usize,
    pub end: usize,
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DecideRequest {
    pub actor: String,
    pub discussion_id: String,
    pub version_id: String,
    pub decision: DecisionChoice,
    #[serde(default)]
    pub seen_versions: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApplyAcceptedRequest {
    pub discussion_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BodyEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DirectEditRequest {
    pub edits: Vec<BodyEdit>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewStep {
    Accept {
        discussion_id: String,
        version_id: String,
    },
    Reject {
        discussion_id: String,
        version_id: String,
    },
    Apply {
        discussion_id: String,
        version_id: String,
    },
    Withdraw {
        discussion_id: String,
        version_id: String,
    },
    Revise {
        discussion_id: String,
        version_id: String,
        replacement: String,
    },
    Edit {
        discussion_id: String,
        event_id: String,
        value: String,
    },
    Delete {
        discussion_id: String,
        event_id: String,
        #[serde(default)]
        value: String,
    },
    React {
        discussion_id: String,
        event_id: String,
        value: String,
    },
    Assign {
        discussion_id: String,
        event_id: String,
        value: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRequest {
    pub actor: String,
    pub steps: Vec<ReviewStep>,
    pub preview: bool,
}

/// Storage-independent document operation for the byte facade.
pub enum DocumentOperation<'a> {
    AddComment(&'a AddCommentRequest),
    Reply(&'a ReplyRequest),
    Reopen(&'a ReopenRequest),
    Resolve(&'a ResolveRequest),
    Suggest(&'a SuggestRequest),
    AddSuggestion(&'a AddSuggestionRequest),
    Reattach(&'a ReattachRequest),
    Decide(&'a DecideRequest),
    ApplyAccepted(&'a ApplyAcceptedRequest),
    DirectEdit(&'a DirectEditRequest),
    DesktopDirectEdit(&'a DirectEditRequest),
    Review(&'a ReviewRequest),
}

/// Projected document produced by a byte-facade mutation.
pub struct ByteMutation {
    pub document: crate::bytes::ByteDocument,
    pub preview: bool,
}

impl fmt::Debug for ByteMutation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ByteMutation")
            .field("document", &self.document)
            .field("preview", &self.preview)
            .finish()
    }
}

/// Projected document and audit receipt produced by byte-facade recovery.
pub struct ByteRecovery {
    pub document: crate::bytes::ByteDocument,
    pub receipt: RecoveryReceipt,
}

impl fmt::Debug for ByteRecovery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ByteRecovery")
            .field("document", &self.document)
            .field("receipt", &self.receipt)
            .finish()
    }
}
