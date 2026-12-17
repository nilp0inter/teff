use std::fmt;
use std::io;
use std::path::PathBuf;

/// Raw output captured from one Git invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandDiagnostics {
    pub operation: &'static str,
    pub argv: Vec<String>,
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl CommandDiagnostics {
    pub fn stdout_lossy(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn stderr_lossy(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

impl fmt::Display for CommandDiagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "git {}", self.argv.join(" "))?;
        if let Some(code) = self.exit_code {
            write!(f, " exited with status {code}")?;
        }
        if !self.stderr.is_empty() {
            write!(f, ": {}", self.stderr_lossy().trim_end())?;
        } else if !self.stdout.is_empty() {
            write!(f, ": {}", self.stdout_lossy().trim_end())?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum GitError {
    Spawn {
        operation: &'static str,
        source: io::Error,
    },
    CommandFailed(Box<CommandDiagnostics>),
    UnexpectedOutput {
        operation: &'static str,
        message: String,
        diagnostics: Box<CommandDiagnostics>,
    },
    NotRepository {
        path: PathBuf,
        diagnostics: Box<CommandDiagnostics>,
    },
    DetachedHead {
        commit: Option<String>,
    },
    NotMainBranch {
        branch: String,
    },
    InvalidPath {
        path: PathBuf,
        reason: &'static str,
    },
    InvalidArgument {
        name: &'static str,
        reason: &'static str,
    },
    MergeInProgress,
    NoMergeInProgress,
    UnmergedPaths(Vec<PathBuf>),
    HeadMismatch {
        expected: String,
        actual: Option<String>,
    },
    NotFastForward {
        expected: String,
        target: String,
    },
}

impl GitError {
    pub fn diagnostics(&self) -> Option<&CommandDiagnostics> {
        match self {
            Self::CommandFailed(diagnostics) => Some(diagnostics.as_ref()),
            Self::UnexpectedOutput { diagnostics, .. } => Some(diagnostics.as_ref()),
            Self::NotRepository { diagnostics, .. } => Some(diagnostics.as_ref()),
            _ => None,
        }
    }
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn { operation, source } => {
                write!(f, "failed to start git for {operation}: {source}")
            }
            Self::CommandFailed(diagnostics) => {
                write!(
                    f,
                    "git command failed during {}: {diagnostics}",
                    diagnostics.operation
                )
            }
            Self::UnexpectedOutput {
                operation,
                message,
                diagnostics,
            } => write!(
                f,
                "unexpected Git output during {operation}: {message} ({diagnostics})"
            ),
            Self::NotRepository { path, diagnostics } => write!(
                f,
                "{} is not inside a Git work tree: {diagnostics}",
                path.display()
            ),
            Self::DetachedHead { commit } => match commit {
                Some(commit) => write!(f, "HEAD is detached at {commit}; main is required"),
                None => write!(f, "HEAD is detached; main is required"),
            },
            Self::NotMainBranch { branch } => {
                write!(f, "current branch is {branch}; Teff writes require main")
            }
            Self::InvalidPath { path, reason } => {
                write!(f, "invalid repository path {}: {reason}", path.display())
            }
            Self::InvalidArgument { name, reason } => {
                write!(f, "invalid {name}: {reason}")
            }
            Self::MergeInProgress => write!(f, "a merge is already in progress"),
            Self::NoMergeInProgress => write!(f, "no merge is in progress"),
            Self::UnmergedPaths(paths) => {
                write!(f, "unmerged paths remain: ")?;
                for (index, path) in paths.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", path.display())?;
                }
                Ok(())
            }
            Self::HeadMismatch { expected, actual } => {
                write!(f, "HEAD changed (expected {expected}, actual {actual:?})")
            }
            Self::NotFastForward { expected, target } => write!(
                f,
                "target {target} is not a strict descendant of {expected}"
            ),
        }
    }
}

impl std::error::Error for GitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn { source, .. } => Some(source),
            _ => None,
        }
    }
}
