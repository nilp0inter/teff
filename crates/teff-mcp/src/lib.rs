//! Offline stdio MCP server for Teff.
//!
//! Tool handlers are thin adapters over the shared `teff-service` operations
//! used by the CLI and desktop UI. No tool edits raw Teff metadata directly.

mod error;
mod params;
mod server;
mod validate;

pub use params::{
    AddCommentParams, AddSuggestionParams, ApplyAcceptedParams, BodyConflictResolutionParam,
    BodyEditParam, CheckParams, CommitDocumentParam, DecideParams, DecisionParam, DirectEditParams,
    DiscussionConflictResolutionParam, DocumentParams, GitCommitParams, GitFetchMergeParams,
    GitPushParams, GitStatusParams, MergeBodyChoiceParam, MergeDiscussionChoiceParam,
    ReattachParams, RecoverDocumentParams, RecoveryModeParam, ReopenParams, ReplyParams,
    ResolveParams, ResolveSemanticConflictsParams, SemanticConflictPlanParam, SemanticMergeParams,
    SuggestRevisionParams,
};
pub use server::TeffMcpServer;
