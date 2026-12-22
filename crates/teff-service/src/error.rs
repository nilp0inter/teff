use std::fmt;
use std::io;
use std::path::PathBuf;

use teff_core::{DomainError, HistoryError};
use teff_format::CodecError;
#[cfg(feature = "native")]
use teff_git::GitError;

#[derive(Debug)]
pub enum ServiceError {
    Io {
        operation: &'static str,
        path: Option<PathBuf>,
        source: io::Error,
    },
    Locked {
        path: PathBuf,
    },
    StaleContentToken {
        expected: String,
        actual: String,
    },
    StaleHead {
        operation: &'static str,
        expected: Option<String>,
        actual: Option<String>,
    },
    StaleDocument {
        path: String,
        expected: crate::types::ContentToken,
        actual: crate::types::ContentToken,
    },
    StaleRemoteHead {
        expected: String,
        actual: Option<String>,
    },
    DirtyWorktree {
        entries: Vec<String>,
    },
    SemanticMerge(String),
    SemanticResolution(String),
    InvalidConflictPlan(String),
    UnresolvedConflicts {
        paths: Vec<String>,
    },
    InvalidInput(String),
    Codec(CodecError),
    Format(String),
    Domain(DomainError),
    History(HistoryError),
    #[cfg(feature = "native")]
    Git(GitError),
    Serialization(String),
    AtomicWrite {
        path: PathBuf,
        source: io::Error,
    },
    QuarantineOverlap {
        start: usize,
        end: usize,
        kind: String,
    },
    PolicyOrRecovery(String),
    InvalidRecoveryRequest(String),
    RecoveryTargetNotFound {
        discussion_id: String,
    },
    InvalidRestoreTarget(String),
    MalformedXmlRecovery(String),
    Validation(String),
}

impl ServiceError {
    pub fn io(operation: &'static str, path: Option<&std::path::Path>, source: io::Error) -> Self {
        Self::Io {
            operation,
            path: path.map(PathBuf::from),
            source,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "io_error",
            Self::Locked { .. } => "locked",
            Self::StaleContentToken { .. } => "stale_content_token",
            Self::StaleHead { .. } => "stale_head",
            Self::StaleDocument { .. } => "stale_document",
            Self::StaleRemoteHead { .. } => "stale_remote_head",
            Self::DirtyWorktree { .. } => "dirty_worktree",
            Self::SemanticMerge(_) => "semantic_merge_error",
            Self::SemanticResolution(_) => "semantic_resolve_error",
            Self::InvalidConflictPlan(_) => "invalid_conflict_plan",
            Self::UnresolvedConflicts { .. } => "unresolved_conflicts",
            Self::InvalidInput(_) => "invalid_input",
            Self::Codec(_) => "codec_error",
            Self::Format(_) => "format_error",
            Self::Domain(_) => "domain_refusal",
            Self::History(_) => "history_error",
            #[cfg(feature = "native")]
            Self::Git(_) => "git_error",
            Self::Serialization(_) => "serialization_error",
            Self::AtomicWrite { .. } => "atomic_write_error",
            Self::QuarantineOverlap { .. } => "quarantine_overlap",
            Self::PolicyOrRecovery(_) => "policy_or_recovery",
            Self::InvalidRecoveryRequest(_) => "invalid_recovery_request",
            Self::RecoveryTargetNotFound { .. } => "recovery_target_not_found",
            Self::InvalidRestoreTarget(_) => "invalid_restore_target",
            Self::MalformedXmlRecovery(_) => "malformed_xml_recovery",
            Self::Validation(_) => "validation_error",
        }
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                operation,
                path,
                source,
            } => match path {
                Some(path) => write!(
                    formatter,
                    "{operation} failed for {}: {source}",
                    path.display()
                ),
                None => write!(formatter, "{operation} failed: {source}"),
            },
            Self::Locked { path } => write!(formatter, "document is locked: {}", path.display()),
            Self::StaleContentToken { expected, actual } => {
                write!(
                    formatter,
                    "stale content token: expected {expected}, actual {actual}"
                )
            }
            Self::StaleHead {
                operation,
                expected,
                actual,
            } => write!(
                formatter,
                "{operation} refused: HEAD changed (expected {expected:?}, actual {actual:?})"
            ),
            Self::StaleDocument {
                path,
                expected,
                actual,
            } => write!(
                formatter,
                "document `{path}` changed: expected token {expected}, actual {actual}"
            ),
            Self::StaleRemoteHead { expected, actual } => write!(
                formatter,
                "remote head mismatch: expected {expected}, actual {actual:?}"
            ),
            Self::DirtyWorktree { entries } => {
                write!(formatter, "worktree is not clean: {}", entries.join(", "))
            }
            Self::SemanticMerge(message) => {
                write!(formatter, "semantic merge failed: {message}")
            }
            Self::SemanticResolution(message) => {
                write!(formatter, "semantic conflict resolution failed: {message}")
            }
            Self::InvalidConflictPlan(message) => {
                write!(formatter, "invalid conflict plan: {message}")
            }
            Self::UnresolvedConflicts { paths } => write!(
                formatter,
                "git conflicts remain outside requested documents: {}",
                paths.join(", ")
            ),
            Self::InvalidInput(message) => write!(formatter, "invalid input: {message}"),
            Self::Codec(error) => write!(formatter, "format codec error: {error}"),
            Self::Format(message) => write!(formatter, "format error: {message}"),
            Self::Domain(error) => error.fmt(formatter),
            Self::History(error) => error.fmt(formatter),
            #[cfg(feature = "native")]
            Self::Git(error) => error.fmt(formatter),
            Self::Serialization(message) => write!(formatter, "serialization error: {message}"),
            Self::AtomicWrite { path, source } => {
                write!(
                    formatter,
                    "atomic write failed for {}: {source}",
                    path.display()
                )
            }
            Self::QuarantineOverlap { start, end, kind } => {
                write!(
                    formatter,
                    "edit [{start}, {end}) overlaps quarantined {kind} region"
                )
            }
            Self::PolicyOrRecovery(message) => {
                write!(formatter, "unsettled policy or recovery: {message}")
            }
            Self::InvalidRecoveryRequest(message) => {
                write!(formatter, "invalid recovery request: {message}")
            }
            Self::RecoveryTargetNotFound { discussion_id } => {
                write!(
                    formatter,
                    "recovery target discussion `{discussion_id}` not found"
                )
            }
            Self::InvalidRestoreTarget(message) => {
                write!(formatter, "invalid restore target: {message}")
            }
            Self::MalformedXmlRecovery(message) => {
                write!(formatter, "malformed XML recovery refused: {message}")
            }
            Self::Validation(message) => write!(formatter, "validation failed: {message}"),
        }
    }
}

impl std::error::Error for ServiceError {}

impl From<CodecError> for ServiceError {
    fn from(error: CodecError) -> Self {
        Self::Codec(error)
    }
}

impl From<DomainError> for ServiceError {
    fn from(error: DomainError) -> Self {
        Self::Domain(error)
    }
}

impl From<HistoryError> for ServiceError {
    fn from(error: HistoryError) -> Self {
        Self::History(error)
    }
}

#[cfg(feature = "native")]
impl From<GitError> for ServiceError {
    fn from(error: GitError) -> Self {
        Self::Git(error)
    }
}

impl From<serde_json::Error> for ServiceError {
    fn from(error: serde_json::Error) -> Self {
        Self::Serialization(error.to_string())
    }
}
