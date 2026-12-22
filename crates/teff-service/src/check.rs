use teff_core::{CheckStatus, file_status};

use crate::document::LoadedDocument;
#[cfg(feature = "native")]
use crate::error::ServiceError;
use crate::types::{ContentToken, FileCheckView};

#[cfg(feature = "native")]
pub(crate) fn check_paths<P: AsRef<std::path::Path>>(
    paths: &[P],
    strict: bool,
) -> Result<crate::types::CheckReport, ServiceError> {
    use teff_core::{CheckInput, CheckStatus as CoreStatus, ci_status};

    let mut inputs = Vec::with_capacity(paths.len());
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let path_ref = path.as_ref();
        match std::fs::read(path_ref) {
            Ok(raw) => {
                let loaded = LoadedDocument::load(raw)?;
                inputs.push(CheckInput::Readable(loaded.core_document().clone()));
                files.push(file_check_view(
                    &loaded,
                    &path_ref.display().to_string(),
                    strict,
                ));
            }
            Err(error) => {
                inputs.push(CheckInput::Unreadable);
                files.push(FileCheckView {
                    path: path_ref.display().to_string(),
                    readable: false,
                    status: status_name(CoreStatus::Unreadable).to_owned(),
                    code: CoreStatus::Unreadable.rank(),
                    content_token: None,
                    valid: false,
                    has_stale: false,
                    diagnostics: vec![crate::types::DiagnosticView {
                        kind: "ReadError".to_owned(),
                        severity: "error".to_owned(),
                        span: None,
                        discussion_id: None,
                        message: error.to_string(),
                    }],
                    discussions: Vec::new(),
                });
            }
        }
    }
    let status = ci_status(&inputs, strict);
    Ok(crate::types::CheckReport {
        strict,
        status: status_name(status).to_owned(),
        code: status.rank(),
        files,
    })
}

/// Builds the readable-document check view from already-loaded bytes.
/// Shared by filesystem and byte-facade callers.
pub(crate) fn file_check_view(loaded: &LoadedDocument, path: &str, strict: bool) -> FileCheckView {
    let status = file_status(loaded.core_document(), strict);
    FileCheckView {
        path: path.to_owned(),
        readable: true,
        status: status_name(status).to_owned(),
        code: status.rank(),
        content_token: Some(ContentToken::from_bytes(loaded.raw())),
        valid: loaded.core_document().valid(),
        has_stale: loaded.core_document().has_stale(),
        diagnostics: loaded.diagnostics_with_stale(),
        discussions: loaded.discussion_summaries(),
    }
}

pub(crate) fn status_name(status: CheckStatus) -> &'static str {
    match status {
        CheckStatus::Ok => "ok",
        CheckStatus::Invalid => "invalid",
        CheckStatus::Unreadable => "unreadable",
    }
}
