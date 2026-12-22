//! Storage-independent byte facade for document operations.
//!
//! `ByteDocument` owns exact raw bytes in memory and performs every inspection,
//! mutation, recovery, publication check, and semantic merge without touching a
//! filesystem or Git. Paths are display identifiers only; they are never opened.
//! Native storage adapters keep their own locking and atomic writes and reuse
//! the same preparation code through this module.

use std::fmt;
use std::path::Path;

use crate::check::file_check_view;
use crate::document::LoadedDocument;
use crate::error::ServiceError;
use crate::recovery::{prepare_recovery_bytes, validate_recovery_request};
use crate::semantic_merge::{document_merge_view, merge_document_bytes, resolve_document_bytes};
use crate::types::{
    ByteMutation, ByteRecovery, ContentToken, DocumentOperation, DocumentView, FileCheckView,
    RecoveryReceipt, RecoveryRequest, SemanticConflictPlan, SemanticDocumentMergeView,
};

/// Document retained as exact raw bytes with shared preparation rules.
pub struct ByteDocument {
    loaded: LoadedDocument,
}

impl fmt::Debug for ByteDocument {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ByteDocument")
            .field("content_token", &self.content_token())
            .field("bytes", &self.as_bytes().len())
            .finish()
    }
}

impl ByteDocument {
    /// Captures raw bytes exactly, including malformed or ambiguous input.
    pub fn from_bytes(raw: Vec<u8>) -> Result<Self, ServiceError> {
        Ok(Self {
            loaded: LoadedDocument::load(raw)?,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.loaded.raw()
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.loaded.into_raw()
    }

    pub fn content_token(&self) -> ContentToken {
        ContentToken::from_bytes(self.as_bytes())
    }

    /// Renders the standard view; `path` is a display identifier, never opened.
    pub fn view(&self, path: &str) -> DocumentView {
        self.loaded.view(Path::new(path))
    }

    pub fn check(&self, path: &str, strict: bool) -> FileCheckView {
        file_check_view(&self.loaded, path, strict)
    }

    /// Publication validity: exact token match plus commit-permitted content.
    /// Valid desynchronization and unresolved reviews remain publishable;
    /// corrupt or ambiguous documents return `validation_error`.
    pub fn validate_for_commit(
        &self,
        path: &str,
        expected: &ContentToken,
    ) -> Result<(), ServiceError> {
        let actual = self.content_token();
        if &actual != expected {
            return Err(ServiceError::StaleDocument {
                path: path.to_owned(),
                expected: expected.clone(),
                actual,
            });
        }
        self.loaded.ensure_valid_for_commit(path)
    }

    /// Verifies the optimistic token, prepares the operation, and returns the
    /// projected document. Nothing is persisted here; `preview` marks requests
    /// whose caller must treat event identifiers and tokens as disposable.
    pub fn prepare(
        &self,
        expected: &ContentToken,
        operation: DocumentOperation<'_>,
    ) -> Result<ByteMutation, ServiceError> {
        let actual = self.content_token();
        if &actual != expected {
            return Err(ServiceError::StaleContentToken {
                expected: expected.0.clone(),
                actual: actual.0,
            });
        }
        let prepared = prepare_operation(&self.loaded, operation)?;
        let document = ByteDocument::from_bytes(prepared.new_raw)?;
        Ok(ByteMutation {
            document,
            preview: prepared.preview,
        })
    }

    /// Prepares recovery against these bytes. `restore_bytes` is required
    /// exactly for `RestoreFromCommit` and refused for other modes.
    pub fn recover(
        &self,
        expected: &ContentToken,
        request: &RecoveryRequest,
        restore_bytes: Option<Vec<u8>>,
    ) -> Result<ByteRecovery, ServiceError> {
        validate_recovery_request(request)?;
        let actual = self.content_token();
        if &actual != expected {
            return Err(ServiceError::StaleContentToken {
                expected: expected.0.clone(),
                actual: actual.0,
            });
        }
        let (new_raw, target) = prepare_recovery_bytes(self.as_bytes(), request, restore_bytes)?;
        let document = ByteDocument::from_bytes(new_raw)?;
        let receipt = RecoveryReceipt {
            mode: request.mode.clone(),
            target,
            actor: request.actor.clone(),
            reason: request.reason.clone(),
            remaining_quarantine: document.loaded.quarantine_view(),
        };
        Ok(ByteRecovery { document, receipt })
    }

    /// Three-way semantic merge of whole documents from raw bytes.
    pub fn semantic_merge(
        path: &str,
        base: &[u8],
        ours: &[u8],
        theirs: &[u8],
    ) -> Result<SemanticDocumentMergeView, ServiceError> {
        let result = merge_document_bytes(path, base, ours, theirs)?;
        Ok(document_merge_view(&result))
    }

    /// Applies an explicit conflict plan and returns the resolved document.
    pub fn resolve_semantic_conflicts(
        path: &str,
        base: &[u8],
        ours: &[u8],
        theirs: &[u8],
        plan: &SemanticConflictPlan,
    ) -> Result<Self, ServiceError> {
        let bytes = resolve_document_bytes(path, base, ours, theirs, plan)?;
        Self::from_bytes(bytes)
    }
}

pub(crate) struct PreparedOperation {
    pub new_raw: Vec<u8>,
    pub preview: bool,
}

/// Shared preparation dispatch used by the byte facade and native sessions.
pub(crate) fn prepare_operation(
    loaded: &LoadedDocument,
    operation: DocumentOperation<'_>,
) -> Result<PreparedOperation, ServiceError> {
    let preview = matches!(operation, DocumentOperation::Review(request) if request.preview);
    let new_raw = match operation {
        DocumentOperation::AddComment(request) => loaded.prepare_add_comment(request)?,
        DocumentOperation::Reply(request) => loaded.prepare_reply(request)?,
        DocumentOperation::Reopen(request) => loaded.prepare_reopen(request)?,
        DocumentOperation::Resolve(request) => loaded.prepare_resolve(request)?,
        DocumentOperation::Suggest(request) => loaded.prepare_suggest(request)?,
        DocumentOperation::AddSuggestion(request) => loaded.prepare_add_suggestion(request)?,
        DocumentOperation::Reattach(request) => loaded.prepare_reattach(request)?,
        DocumentOperation::Decide(request) => loaded.prepare_decide(request)?,
        DocumentOperation::ApplyAccepted(request) => loaded.prepare_apply_accepted(request)?,
        DocumentOperation::DirectEdit(request) => loaded.prepare_direct_edit(request)?,
        DocumentOperation::DesktopDirectEdit(request) => {
            loaded.prepare_desktop_direct_edit(request)?
        }
        DocumentOperation::Review(request) => loaded.prepare_review(request)?,
    };
    Ok(PreparedOperation { new_raw, preview })
}
