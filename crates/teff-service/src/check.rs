use std::path::Path;

use teff_core::{CheckInput, CheckStatus, ci_status, file_status};

use crate::document::LoadedDocument;
use crate::error::ServiceError;
use crate::types::{CheckReport, ContentToken, DiagnosticView, FileCheckView};

pub(crate) fn check_paths<P>(paths: &[P], strict: bool) -> Result<CheckReport, ServiceError>
where
    P: AsRef<Path>,
{
    let mut inputs = Vec::with_capacity(paths.len());
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let path_ref = path.as_ref();
        match std::fs::read(path_ref) {
            Ok(raw) => {
                let token = ContentToken::from_bytes(&raw);
                let loaded = LoadedDocument::load(raw)?;
                let status = file_status(loaded.core_document(), strict);
                inputs.push(CheckInput::Readable(loaded.core_document().clone()));
                files.push(FileCheckView {
                    path: path_ref.display().to_string(),
                    readable: true,
                    status: status_name(status).to_owned(),
                    code: status.rank(),
                    content_token: Some(token),
                    valid: loaded.core_document().valid(),
                    has_stale: loaded.core_document().has_stale(),
                    diagnostics: loaded.diagnostics_with_stale(),
                    discussions: loaded.discussion_summaries(),
                });
            }
            Err(error) => {
                inputs.push(CheckInput::Unreadable);
                files.push(FileCheckView {
                    path: path_ref.display().to_string(),
                    readable: false,
                    status: status_name(CheckStatus::Unreadable).to_owned(),
                    code: CheckStatus::Unreadable.rank(),
                    content_token: None,
                    valid: false,
                    has_stale: false,
                    diagnostics: vec![DiagnosticView {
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
    Ok(CheckReport {
        strict,
        status: status_name(status).to_owned(),
        code: status.rank(),
        files,
    })
}

fn status_name(status: CheckStatus) -> &'static str {
    match status {
        CheckStatus::Ok => "ok",
        CheckStatus::Invalid => "invalid",
        CheckStatus::Unreadable => "unreadable",
    }
}
