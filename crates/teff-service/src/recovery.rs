use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use teff_core::EventId;
use teff_format::{Document as FormatDocument, EventElement, RecoveryError};
use teff_git::Git;

use crate::document::LoadedDocument;
use crate::error::ServiceError;
use crate::lock::{DocumentLock, read_bytes_locked};
use crate::types::{ContentToken, RecoveryMode, RecoveryReceipt, RecoveryRequest, RecoveryView};

fn map_format_recovery_error(error: RecoveryError, discussion_id: &str) -> ServiceError {
    match error {
        RecoveryError::MissingDiscussion => ServiceError::RecoveryTargetNotFound {
            discussion_id: discussion_id.to_owned(),
        },
        RecoveryError::MalformedMetadata => ServiceError::MalformedXmlRecovery(
            "format recovery refused malformed XML or metadata".to_owned(),
        ),
        RecoveryError::AmbiguousBoundaries => ServiceError::InvalidRecoveryRequest(
            "format recovery refused ambiguous boundaries".to_owned(),
        ),
        RecoveryError::NoCorruption => ServiceError::InvalidRecoveryRequest(
            "discussion root is already valid; recovery is not needed".to_owned(),
        ),
        RecoveryError::InvalidAuditEvent => ServiceError::InvalidRecoveryRequest(
            "format recovery rejected the audit event".to_owned(),
        ),
        RecoveryError::AssociationFailure => ServiceError::InvalidRecoveryRequest(
            "format recovery could not isolate the discussion safely".to_owned(),
        ),
    }
}

fn utc_timestamp_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = (seconds / 86_400) as i64;
    let day_seconds = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        day_seconds / 3600,
        (day_seconds % 3600) / 60,
        day_seconds % 60
    )
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = (z - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

fn restore_from_commit(path: &Path, commit: &str) -> Result<Vec<u8>, ServiceError> {
    if commit.trim().is_empty() {
        return Err(ServiceError::InvalidRestoreTarget(
            "commit must not be empty".to_owned(),
        ));
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let git = Git::open(parent).map_err(|error| {
        ServiceError::InvalidRestoreTarget(format!("document is not in a Git repository: {error}"))
    })?;
    let root = std::fs::canonicalize(git.root()).map_err(|error| {
        ServiceError::InvalidRestoreTarget(format!("cannot resolve repository root: {error}"))
    })?;
    let document_path = std::fs::canonicalize(path).map_err(|error| {
        ServiceError::InvalidRestoreTarget(format!("cannot resolve document path: {error}"))
    })?;
    let relative = document_path.strip_prefix(&root).map_err(|_| {
        ServiceError::InvalidRestoreTarget(
            "document is outside the Git repository worktree".to_owned(),
        )
    })?;
    let bytes = git.read_document_bytes(commit, relative).map_err(|error| {
        ServiceError::InvalidRestoreTarget(format!(
            "cannot read `{}` from commit `{commit}`: {error}",
            relative.display()
        ))
    })?;
    let parsed = FormatDocument::parse(&bytes);
    if !parsed.is_valid() {
        let details = if parsed.diagnostics().is_empty() {
            "root mismatch or quarantine present".to_owned()
        } else {
            parsed
                .diagnostics()
                .iter()
                .map(|diagnostic| format!("{:?}: {}", diagnostic.kind, diagnostic.message))
                .collect::<Vec<_>>()
                .join("; ")
        };
        return Err(ServiceError::InvalidRestoreTarget(format!(
            "restored document is invalid ({details})"
        )));
    }
    Ok(bytes)
}

pub(crate) fn recover_document(
    path: &Path,
    expected: &ContentToken,
    request: &RecoveryRequest,
) -> Result<RecoveryView, ServiceError> {
    if request.actor.trim().is_empty() || request.reason.trim().is_empty() {
        return Err(ServiceError::InvalidRecoveryRequest(
            "document recovery requires non-empty actor and reason".to_owned(),
        ));
    }
    let lock = DocumentLock::try_acquire(path)?;
    let raw = read_bytes_locked(path, &lock)?;
    let actual_token = ContentToken::from_bytes(&raw);
    if &actual_token != expected {
        return Err(ServiceError::StaleContentToken {
            expected: expected.0.clone(),
            actual: actual_token.0,
        });
    }
    let (new_raw, target) = match &request.mode {
        RecoveryMode::RestoreFromCommit { commit } => {
            (restore_from_commit(path, commit)?, commit.clone())
        }
        RecoveryMode::RemoveDiscussion { discussion_id } => {
            let document = FormatDocument::parse(&raw);
            let bytes = document
                .recover_remove(discussion_id)
                .map_err(|error| map_format_recovery_error(error, discussion_id))?;
            (bytes, discussion_id.clone())
        }
        RecoveryMode::AcceptCurrentBytes { discussion_id } => {
            let document = FormatDocument::parse(&raw);
            let audit_event = EventElement::new(
                "teff-event",
                vec![
                    ("id".to_owned(), EventId::new_v7().to_string()),
                    ("kind".to_owned(), "recover".to_owned()),
                    ("actor".to_owned(), request.actor.clone()),
                    ("reason".to_owned(), request.reason.clone()),
                    ("timestamp".to_owned(), utc_timestamp_now()),
                ],
            )
            .map_err(|error| {
                ServiceError::InvalidRecoveryRequest(format!(
                    "invalid recovery audit event: {error}"
                ))
            })?;
            let bytes = document
                .recover_accept_current(discussion_id, audit_event)
                .map_err(|error| map_format_recovery_error(error, discussion_id))?;
            (bytes, discussion_id.clone())
        }
    };
    crate::atomic_write(path, &new_raw)?;
    let loaded = LoadedDocument::load(new_raw)?;
    let document = loaded.view(path);
    let receipt = RecoveryReceipt {
        mode: request.mode.clone(),
        target,
        actor: request.actor.clone(),
        reason: request.reason.clone(),
        remaining_quarantine: document.quarantine.clone(),
    };
    Ok(RecoveryView { document, receipt })
}
