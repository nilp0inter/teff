use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use teff_git::{ConflictEntry, Git, HeadState, MergeOutcome, PushStatus, RepoStatus, StatusKind};

use crate::document::LoadedDocument;
use crate::error::ServiceError;
use crate::lock::DocumentLock;
use crate::types::{
    ContentToken, GitCommitRequest, GitCommitView, GitConflictView, GitFetchMergeRequest,
    GitMergeView, GitPushRequest, GitPushView, GitStatusEntryView, GitStatusView,
};

pub(crate) fn status(path: &Path) -> Result<GitStatusView, ServiceError> {
    let git = Git::open(path)?;
    status_view(&git, git.status()?)
}

fn status_view(_git: &Git, status: RepoStatus) -> Result<GitStatusView, ServiceError> {
    let (branch, commit, detached) = match &status.head {
        HeadState::Branch { name, commit } => (Some(name.clone()), commit.clone(), false),
        HeadState::Detached { commit } => (None, Some(commit.clone()), true),
    };
    Ok(GitStatusView {
        on_main: status.is_on_main(),
        branch,
        commit,
        detached,
        clean: status.is_clean(),
        upstream: status.upstream.clone(),
        ahead: status.ahead,
        behind: status.behind,
        entries: status
            .entries
            .iter()
            .map(|entry| GitStatusEntryView {
                path: entry.path.display().to_string(),
                original_path: entry
                    .original_path
                    .as_ref()
                    .map(|path| path.display().to_string()),
                kind: match entry.kind {
                    StatusKind::Ordinary => "ordinary",
                    StatusKind::RenameOrCopy => "rename_or_copy",
                    StatusKind::Unmerged => "unmerged",
                    StatusKind::Untracked => "untracked",
                    StatusKind::Ignored => "ignored",
                }
                .to_owned(),
                index_status: entry.index_status.map(|value| value.to_string()),
                worktree_status: entry.worktree_status.map(|value| value.to_string()),
            })
            .collect(),
    })
}

pub(crate) fn head_from_status(status: &RepoStatus) -> Option<String> {
    match &status.head {
        HeadState::Branch { commit, .. } => commit.clone(),
        HeadState::Detached { commit } => Some(commit.clone()),
    }
}

pub(crate) fn stale_head(
    operation: &'static str,
    expected: Option<String>,
    actual: Option<String>,
) -> ServiceError {
    ServiceError::StaleHead {
        operation,
        expected,
        actual,
    }
}

pub(crate) fn relative_document_path(raw: &str) -> Result<PathBuf, ServiceError> {
    let path = Path::new(raw);
    let valid = !raw.is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
    if valid {
        Ok(path.to_path_buf())
    } else {
        Err(ServiceError::InvalidInput(format!(
            "document path `{raw}` must be a relative normalized path"
        )))
    }
}

pub(crate) fn commit_signed(
    path: &Path,
    request: &GitCommitRequest,
) -> Result<GitCommitView, ServiceError> {
    let git = Git::open(path)?;
    git.require_main_branch()?;
    let actual_head = head_from_status(&git.status()?);
    if request.expected_head != actual_head {
        return Err(stale_head(
            "commit",
            request.expected_head.clone(),
            actual_head,
        ));
    }

    let root = git.root().to_path_buf();
    let mut documents = Vec::with_capacity(request.documents.len());
    let mut lock_paths = BTreeMap::<PathBuf, ()>::new();
    for document in &request.documents {
        let relative = relative_document_path(&document.path)?;
        let absolute = root.join(&relative);
        lock_paths.insert(absolute.clone(), ());
        documents.push((document, relative, absolute));
    }

    let mut locks = Vec::with_capacity(lock_paths.len());
    for absolute in lock_paths.keys() {
        locks.push(DocumentLock::try_acquire(absolute)?);
    }

    let mut stage_paths = Vec::with_capacity(documents.len());
    for (document, relative, absolute) in &documents {
        let raw = std::fs::read(absolute).map_err(|error| {
            ServiceError::io("read document before commit", Some(absolute), error)
        })?;
        let actual_token = ContentToken::from_bytes(&raw);
        if actual_token != document.content_token {
            return Err(ServiceError::StaleDocument {
                path: document.path.clone(),
                expected: document.content_token.clone(),
                actual: actual_token,
            });
        }
        let loaded = LoadedDocument::load(raw)?;
        if !loaded.core_document().valid() {
            return Err(ServiceError::Validation(format!(
                "document {} is not valid for commit",
                document.path
            )));
        }
        stage_paths.push(relative.clone());
    }

    let current_head = head_from_status(&git.status()?);
    if request.expected_head != current_head {
        return Err(stale_head(
            "commit",
            request.expected_head.clone(),
            current_head,
        ));
    }

    let staged = git.stage_documents(&stage_paths)?;
    let outcome = git.commit_signed(&request.message)?;
    drop(locks);
    Ok(GitCommitView {
        commit: outcome.commit,
        branch: outcome.branch,
        staged_paths: staged
            .paths
            .iter()
            .map(|path| path.display().to_string())
            .collect(),
        message: request.message.clone(),
    })
}

pub(crate) fn fetch_merge_main(
    path: &Path,
    request: &GitFetchMergeRequest,
) -> Result<GitMergeView, ServiceError> {
    let git = Git::open(path)?;
    git.require_main_branch()?;
    let status = git.status()?;
    let actual_head = head_from_status(&status);
    if actual_head.as_deref() != Some(request.expected_head.as_str()) {
        return Err(stale_head(
            "fetch/merge",
            Some(request.expected_head.clone()),
            actual_head,
        ));
    }
    if !status.is_clean() {
        return Err(ServiceError::DirtyWorktree {
            entries: status
                .entries
                .iter()
                .map(|entry| entry.path.display().to_string())
                .collect(),
        });
    }
    let outcome = git.fetch_and_merge_main(&request.remote)?;
    Ok(match outcome {
        MergeOutcome::UpToDate { commit, .. } => GitMergeView {
            outcome: "up_to_date".to_owned(),
            commit: Some(commit),
            previous: None,
            target: None,
            conflicts: Vec::new(),
        },
        MergeOutcome::FastForward {
            previous, commit, ..
        } => GitMergeView {
            outcome: "fast_forward".to_owned(),
            commit: Some(commit),
            previous,
            target: None,
            conflicts: Vec::new(),
        },
        MergeOutcome::Merged {
            previous, commit, ..
        } => GitMergeView {
            outcome: "merged".to_owned(),
            commit: Some(commit),
            previous,
            target: None,
            conflicts: Vec::new(),
        },
        MergeOutcome::Conflicts { conflicts, .. } => GitMergeView {
            outcome: "conflicts".to_owned(),
            commit: None,
            previous: None,
            target: None,
            conflicts: conflicts.iter().map(conflict_view).collect(),
        },
    })
}

fn conflict_view(conflict: &ConflictEntry) -> GitConflictView {
    GitConflictView {
        path: conflict.path.display().to_string(),
        stages: conflict
            .stages
            .iter()
            .map(|stage| format!("{}:{}:{}", stage.stage, stage.mode, stage.object))
            .collect(),
    }
}

pub(crate) fn push_main(
    path: &Path,
    request: &GitPushRequest,
) -> Result<GitPushView, ServiceError> {
    let git = Git::open(path)?;
    git.require_main_branch()?;
    let actual_head = head_from_status(&git.status()?);
    if actual_head.as_deref() != Some(request.expected_head.as_str()) {
        return Err(stale_head(
            "push",
            Some(request.expected_head.clone()),
            actual_head,
        ));
    }
    let outcome = git.push_main(&request.remote)?;
    Ok(GitPushView {
        remote: outcome.remote,
        refspec: outcome.refspec,
        status: match outcome.status {
            PushStatus::NewBranch => "new_branch",
            PushStatus::FastForward => "fast_forward",
            PushStatus::UpToDate => "up_to_date",
        }
        .to_owned(),
        summary: outcome.summary,
    })
}
