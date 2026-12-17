//! Shared Teff application boundary for CLI, MCP, and Tauri.
//!
//! Every document mutation reloads exact raw bytes under an advisory exclusive
//! lock, verifies the optimistic content token, validates core/format rules,
//! and performs a durable atomic replacement.

mod check;
mod document;
mod error;
mod git;
mod lock;
mod recovery;
mod semantic_merge;
mod types;

use std::io::Write;
use std::path::{Path, PathBuf};

use atomic_write_file::AtomicWriteFile;

use crate::document::LoadedDocument;
use crate::lock::{DocumentLock, read_bytes_locked};

pub use error::ServiceError;
pub use lock::DocumentLock as AdvisoryDocumentLock;
pub use types::*;

/// Application service facade for document editing, checks, and Git operations.
#[derive(Clone, Copy, Debug, Default)]
pub struct TeffService;

impl TeffService {
    pub fn open_session(path: impl AsRef<Path>) -> Result<DocumentSession, ServiceError> {
        let path = path.as_ref().to_path_buf();
        let lock = DocumentLock::try_acquire(&path)?;
        Ok(DocumentSession { path, lock })
    }

    pub fn open_document(path: impl AsRef<Path>) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.reload()
    }

    pub fn reload_document(path: impl AsRef<Path>) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.reload()
    }

    pub fn add_comment(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &AddCommentRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.add_comment(expected, request)
    }

    pub fn reply(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &ReplyRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.reply(expected, request)
    }

    pub fn reopen(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &ReopenRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.reopen(expected, request)
    }

    pub fn resolve(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &ResolveRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.resolve(expected, request)
    }

    pub fn suggest(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &SuggestRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.suggest(expected, request)
    }

    pub fn add_suggestion(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &AddSuggestionRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.add_suggestion(expected, request)
    }

    pub fn reattach(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &ReattachRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.reattach(expected, request)
    }

    pub fn decide(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &DecideRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.decide(expected, request)
    }

    pub fn apply_accepted(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &ApplyAcceptedRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.apply_accepted(expected, request)
    }

    pub fn direct_edit(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &DirectEditRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.direct_edit(expected, request)
    }

    pub fn desktop_direct_edit(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &DirectEditRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.desktop_direct_edit(expected, request)
    }

    pub fn review(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &ReviewRequest,
    ) -> Result<DocumentView, ServiceError> {
        Self::open_session(path)?.review(expected, request)
    }

    pub fn check_paths<P: AsRef<Path>>(
        paths: &[P],
        strict: bool,
    ) -> Result<CheckReport, ServiceError> {
        check::check_paths(paths, strict)
    }

    pub fn git_status(path: impl AsRef<Path>) -> Result<GitStatusView, ServiceError> {
        git::status(path.as_ref())
    }

    pub fn git_commit_signed(
        repo_path: impl AsRef<Path>,
        request: &GitCommitRequest,
    ) -> Result<GitCommitView, ServiceError> {
        git::commit_signed(repo_path.as_ref(), request)
    }

    pub fn git_fetch_merge_main(
        repo_path: impl AsRef<Path>,
        request: &GitFetchMergeRequest,
    ) -> Result<GitMergeView, ServiceError> {
        git::fetch_merge_main(repo_path.as_ref(), request)
    }

    pub fn git_push_main(
        repo_path: impl AsRef<Path>,
        request: &GitPushRequest,
    ) -> Result<GitPushView, ServiceError> {
        git::push_main(repo_path.as_ref(), request)
    }

    pub fn recover_document(
        path: impl AsRef<Path>,
        expected: &ContentToken,
        request: &RecoveryRequest,
    ) -> Result<RecoveryView, ServiceError> {
        recovery::recover_document(path.as_ref(), expected, request)
    }

    pub fn semantic_merge(
        repo_path: impl AsRef<Path>,
        request: &SemanticMergeRequest,
    ) -> Result<SemanticMergeView, ServiceError> {
        semantic_merge::semantic_merge(repo_path.as_ref(), request)
    }

    pub fn resolve_semantic_conflicts(
        repo_path: impl AsRef<Path>,
        request: &ResolveSemanticConflictsRequest,
    ) -> Result<SemanticMergeView, ServiceError> {
        semantic_merge::resolve_semantic_conflicts(repo_path.as_ref(), request)
    }
}

/// Open document session holding an advisory exclusive lock.
#[derive(Debug)]
pub struct DocumentSession {
    path: PathBuf,
    lock: DocumentLock,
}

impl DocumentSession {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn reload(&self) -> Result<DocumentView, ServiceError> {
        let raw = read_bytes_locked(&self.path, &self.lock)?;
        let loaded = LoadedDocument::load(raw)?;
        Ok(loaded.view(&self.path))
    }

    pub fn add_comment(
        &self,
        expected: &ContentToken,
        request: &AddCommentRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| loaded.prepare_add_comment(request))
    }

    pub fn reply(
        &self,
        expected: &ContentToken,
        request: &ReplyRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| loaded.prepare_reply(request))
    }

    pub fn reopen(
        &self,
        expected: &ContentToken,
        request: &ReopenRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| loaded.prepare_reopen(request))
    }

    pub fn resolve(
        &self,
        expected: &ContentToken,
        request: &ResolveRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| loaded.prepare_resolve(request))
    }

    pub fn suggest(
        &self,
        expected: &ContentToken,
        request: &SuggestRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| loaded.prepare_suggest(request))
    }

    pub fn add_suggestion(
        &self,
        expected: &ContentToken,
        request: &AddSuggestionRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| loaded.prepare_add_suggestion(request))
    }

    pub fn reattach(
        &self,
        expected: &ContentToken,
        request: &ReattachRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| loaded.prepare_reattach(request))
    }

    pub fn decide(
        &self,
        expected: &ContentToken,
        request: &DecideRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| loaded.prepare_decide(request))
    }

    pub fn apply_accepted(
        &self,
        expected: &ContentToken,
        request: &ApplyAcceptedRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| loaded.prepare_apply_accepted(request))
    }

    pub fn direct_edit(
        &self,
        expected: &ContentToken,
        request: &DirectEditRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| loaded.prepare_direct_edit(request))
    }

    pub fn desktop_direct_edit(
        &self,
        expected: &ContentToken,
        request: &DirectEditRequest,
    ) -> Result<DocumentView, ServiceError> {
        self.mutate(expected, |loaded| {
            loaded.prepare_desktop_direct_edit(request)
        })
    }

    pub fn review(
        &self,
        expected: &ContentToken,
        request: &ReviewRequest,
    ) -> Result<DocumentView, ServiceError> {
        let raw = read_bytes_locked(&self.path, &self.lock)?;
        let actual = ContentToken::from_bytes(&raw);
        if &actual != expected {
            return Err(ServiceError::StaleContentToken {
                expected: expected.0.clone(),
                actual: actual.0,
            });
        }
        let loaded = LoadedDocument::load(raw)?;
        let new_raw = loaded.prepare_review(request)?;
        if !request.preview {
            atomic_write(&self.path, &new_raw)?;
        }
        let next = LoadedDocument::load(new_raw)?;
        Ok(next.view(&self.path))
    }

    fn mutate<F>(&self, expected: &ContentToken, prepare: F) -> Result<DocumentView, ServiceError>
    where
        F: FnOnce(&LoadedDocument) -> Result<Vec<u8>, ServiceError>,
    {
        let raw = read_bytes_locked(&self.path, &self.lock)?;
        let actual = ContentToken::from_bytes(&raw);
        if &actual != expected {
            return Err(ServiceError::StaleContentToken {
                expected: expected.0.clone(),
                actual: actual.0,
            });
        }
        let loaded = LoadedDocument::load(raw)?;
        let new_raw = prepare(&loaded)?;
        atomic_write(&self.path, &new_raw)?;
        let next = LoadedDocument::load(new_raw)?;
        Ok(next.view(&self.path))
    }
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), ServiceError> {
    let mut file = AtomicWriteFile::open(path).map_err(|source| ServiceError::AtomicWrite {
        path: path.to_path_buf(),
        source,
    })?;
    file.write_all(bytes)
        .map_err(|source| ServiceError::AtomicWrite {
            path: path.to_path_buf(),
            source,
        })?;
    file.commit().map_err(|source| ServiceError::AtomicWrite {
        path: path.to_path_buf(),
        source,
    })?;
    sync_parent_directory(path)?;
    Ok(())
}

fn sync_parent_directory(path: &Path) -> Result<(), ServiceError> {
    #[cfg(unix)]
    {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let directory =
            std::fs::File::open(parent).map_err(|source| ServiceError::AtomicWrite {
                path: path.to_path_buf(),
                source,
            })?;
        directory
            .sync_all()
            .map_err(|source| ServiceError::AtomicWrite {
                path: path.to_path_buf(),
                source,
            })?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}
