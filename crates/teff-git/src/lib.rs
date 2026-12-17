//! Typed adapter over the system Git CLI for local Teff repositories.
//!
//! The adapter invokes `git` with fixed arguments (and no shell), parses
//! machine-readable output where available, and keeps Teff writes on `main`.
//! It never resolves content conflicts or rewrites history on its own.

mod command;
mod error;
mod merge;
mod repo;
mod signature;
mod status;
mod util;

pub use error::{CommandDiagnostics, GitError};
pub use merge::{ConflictEntry, ConflictStage, MergeOutcome, PreparedMerge};
pub use repo::{
    AbortOutcome, CommitOutcome, FastForwardOutcome, FetchOutcome, Git, PushOutcome, PushStatus,
    StageOutcome, MAIN_BRANCH,
};
pub use signature::{CommitSignature, SignatureFormat, SignatureStatus};
pub use status::{HeadState, RepoStatus, StatusEntry, StatusKind};
