//! Tauri IPC commands. These are thin adapters over `teff-service` so the
//! desktop UI uses the same validated operations and domain results as MCP
//! and the CLI.

use std::path::PathBuf;

use tauri::State;
use teff_service::{
    AddCommentRequest, AddSuggestionRequest, ApplyAcceptedRequest, ContentToken, DecideRequest,
    DirectEditRequest, DocumentView, GitCommitRequest, GitCommitView, GitFetchMergeRequest,
    GitMergeView, GitPushRequest, GitPushView, GitStatusView, ReattachRequest, RecoveryRequest,
    RecoveryView, ReopenRequest, ReplyRequest, ResolveRequest, ResolveSemanticConflictsRequest,
    ReviewRequest, SemanticMergeRequest, SemanticMergeView, ServiceError, SuggestRequest,
    TeffService,
};

use crate::error::CommandError;
use crate::workspace::{
    DocumentFingerprint, DocumentWatcher, GitCommitSummary, GitIdentityView, WorkspaceListing,
    create_directory_impl, create_document_impl, default_workspace_path_impl,
    document_fingerprint_impl, git_recent_commits_impl, git_remotes_impl, git_user_identity_impl,
    list_workspace_files_impl, rename_document_impl,
};

#[tauri::command(rename_all = "snake_case")]
pub fn open_document(path: String) -> Result<DocumentView, CommandError> {
    Ok(TeffService::open_document(&path)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn reload_document(path: String) -> Result<DocumentView, CommandError> {
    Ok(TeffService::reload_document(&path)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn add_comment(
    path: String,
    expected: ContentToken,
    request: AddCommentRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::add_comment(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn reply(
    path: String,
    expected: ContentToken,
    request: ReplyRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::reply(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn reopen(
    path: String,
    expected: ContentToken,
    request: ReopenRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::reopen(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn resolve(
    path: String,
    expected: ContentToken,
    request: ResolveRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::resolve(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn suggest(
    path: String,
    expected: ContentToken,
    request: SuggestRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::suggest(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn add_suggestion(
    path: String,
    expected: ContentToken,
    request: AddSuggestionRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::add_suggestion(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn reattach(
    path: String,
    expected: ContentToken,
    request: ReattachRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::reattach(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn decide(
    path: String,
    expected: ContentToken,
    request: DecideRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::decide(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn apply_accepted(
    path: String,
    expected: ContentToken,
    request: ApplyAcceptedRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::apply_accepted(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn direct_edit(
    path: String,
    expected: ContentToken,
    request: DirectEditRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::desktop_direct_edit(
        &path, &expected, &request,
    )?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn review(
    path: String,
    expected: ContentToken,
    request: ReviewRequest,
) -> Result<DocumentView, CommandError> {
    Ok(TeffService::review(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn recover_document(
    path: String,
    expected: ContentToken,
    request: RecoveryRequest,
) -> Result<RecoveryView, CommandError> {
    Ok(TeffService::recover_document(&path, &expected, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn git_status(path: String) -> Result<GitStatusView, CommandError> {
    Ok(TeffService::git_status(&path)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn git_repo_root(path: String) -> Result<String, CommandError> {
    let git = teff_git::Git::open(&path).map_err(ServiceError::from)?;
    Ok(git.root().display().to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub fn git_commit_signed(
    repo_path: String,
    request: GitCommitRequest,
) -> Result<GitCommitView, CommandError> {
    Ok(TeffService::git_commit_signed(&repo_path, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn git_fetch_merge_main(
    repo_path: String,
    request: GitFetchMergeRequest,
) -> Result<GitMergeView, CommandError> {
    Ok(TeffService::git_fetch_merge_main(&repo_path, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn git_push_main(
    repo_path: String,
    request: GitPushRequest,
) -> Result<GitPushView, CommandError> {
    Ok(TeffService::git_push_main(&repo_path, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn semantic_merge(
    repo_path: String,
    request: SemanticMergeRequest,
) -> Result<SemanticMergeView, CommandError> {
    Ok(TeffService::semantic_merge(&repo_path, &request)?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn resolve_semantic_conflicts(
    repo_path: String,
    request: ResolveSemanticConflictsRequest,
) -> Result<SemanticMergeView, CommandError> {
    Ok(TeffService::resolve_semantic_conflicts(
        &repo_path, &request,
    )?)
}

#[tauri::command(rename_all = "snake_case")]
pub fn default_workspace_path() -> Result<Option<String>, CommandError> {
    default_workspace_path_impl()
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_workspace_files(root: String) -> Result<WorkspaceListing, CommandError> {
    list_workspace_files_impl(&root)
}

#[tauri::command(rename_all = "snake_case")]
pub fn create_document(
    path: String,
    initial_content: Option<String>,
) -> Result<DocumentView, CommandError> {
    create_document_impl(&path, initial_content)
}

#[tauri::command(rename_all = "snake_case")]
pub fn create_directory(path: String) -> Result<String, CommandError> {
    create_directory_impl(&path)
}

#[tauri::command(rename_all = "snake_case")]
pub fn rename_document(from: String, to: String) -> Result<String, CommandError> {
    rename_document_impl(&from, &to)
}

#[tauri::command(rename_all = "snake_case")]
pub fn git_user_identity(path: Option<String>) -> Result<GitIdentityView, CommandError> {
    Ok(git_user_identity_impl(path.as_deref()))
}

#[tauri::command(rename_all = "snake_case")]
pub fn git_remotes(repo_path: String) -> Result<Vec<String>, CommandError> {
    git_remotes_impl(&repo_path)
}

#[tauri::command(rename_all = "snake_case")]
pub fn git_recent_commits(
    repo_path: String,
    relative_path: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<GitCommitSummary>, CommandError> {
    git_recent_commits_impl(&repo_path, relative_path.as_deref(), limit)
}

#[tauri::command(rename_all = "snake_case")]
pub fn document_fingerprint(path: String) -> Result<DocumentFingerprint, CommandError> {
    document_fingerprint_impl(&path)
}

#[tauri::command(rename_all = "snake_case")]
pub fn watch_document(
    watcher: State<'_, DocumentWatcher>,
    path: Option<String>,
    known_token: Option<String>,
) -> Result<(), CommandError> {
    let target = path
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    watcher.set_target(target, known_token);
    Ok(())
}
