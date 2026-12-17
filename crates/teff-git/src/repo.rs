use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::command::{os_args, run_git, RawOutput};
use crate::error::{CommandDiagnostics, GitError};
use crate::merge::{parse_conflicts, ConflictEntry, MergeOutcome, PreparedMerge};
use crate::signature::{
    parse_signature_fields, parse_signature_format, CommitSignature, SignatureStatus,
};
use crate::status::{parse_status, RepoStatus};
use crate::util::{git_bytes_to_path, trim_trailing_line_end};

pub const MAIN_BRANCH: &str = "main";

const MAIN_REFSPEC: &str = "refs/heads/main:refs/heads/main";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageOutcome {
    pub paths: Vec<PathBuf>,
    pub diagnostics: CommandDiagnostics,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitOutcome {
    pub commit: String,
    pub branch: String,
    pub diagnostics: CommandDiagnostics,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchOutcome {
    pub remote: String,
    pub tracking_ref: String,
    pub commit: String,
    pub diagnostics: CommandDiagnostics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushStatus {
    NewBranch,
    FastForward,
    UpToDate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushOutcome {
    pub remote: String,
    pub refspec: String,
    pub status: PushStatus,
    pub summary: String,
    pub diagnostics: CommandDiagnostics,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastForwardOutcome {
    pub previous: String,
    pub commit: String,
    pub diagnostics: CommandDiagnostics,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbortOutcome {
    pub diagnostics: CommandDiagnostics,
}

#[derive(Debug, Clone)]
pub struct Git {
    root: PathBuf,
    env: Vec<(OsString, OsString)>,
}

impl Git {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, GitError> {
        Self::open_with_env(path, std::iter::empty::<(OsString, OsString)>())
    }

    pub fn open_with_env<P, I, K, V>(path: P, env: I) -> Result<Self, GitError>
    where
        P: AsRef<Path>,
        I: IntoIterator<Item = (K, V)>,
        K: Into<OsString>,
        V: Into<OsString>,
    {
        let path = path.as_ref();
        let env: Vec<(OsString, OsString)> = env
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect();
        let args = os_args(&["rev-parse", "--show-toplevel"]);
        let probe = run_git(path, &env, "discover", &args)?;
        if !probe.success {
            return Err(GitError::NotRepository {
                path: path.to_path_buf(),
                diagnostics: Box::new(probe.diagnostics),
            });
        }
        let root_bytes = trim_trailing_line_end(&probe.diagnostics.stdout);
        if root_bytes.is_empty() {
            return Err(GitError::UnexpectedOutput {
                operation: "discover",
                message: "empty work-tree root".to_owned(),
                diagnostics: Box::new(probe.diagnostics),
            });
        }
        let root = match git_bytes_to_path(root_bytes) {
            Ok(root) => root,
            Err(message) => {
                return Err(GitError::UnexpectedOutput {
                    operation: "discover",
                    message,
                    diagnostics: Box::new(probe.diagnostics),
                });
            }
        };
        Ok(Self { root, env })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn run(&self, operation: &'static str, args: &[OsString]) -> Result<RawOutput, GitError> {
        run_git(&self.root, &self.env, operation, args)
    }

    fn run_checked(
        &self,
        operation: &'static str,
        args: &[OsString],
    ) -> Result<CommandDiagnostics, GitError> {
        self.run(operation, args)?.checked()
    }

    pub fn require_main_branch(&self) -> Result<(), GitError> {
        let args = os_args(&["symbolic-ref", "--quiet", "--short", "HEAD"]);
        let output = self.run("require_main_branch", &args)?;
        if output.success {
            let name = trim_trailing_line_end(&output.diagnostics.stdout);
            if name == MAIN_BRANCH.as_bytes() {
                return Ok(());
            }
            return Err(GitError::NotMainBranch {
                branch: String::from_utf8_lossy(name).into_owned(),
            });
        }
        if output.diagnostics.exit_code == Some(1) {
            let commit = self.resolve_head_optional()?;
            return Err(GitError::DetachedHead { commit });
        }
        Err(GitError::CommandFailed(Box::new(output.diagnostics)))
    }

    pub fn status(&self) -> Result<RepoStatus, GitError> {
        let args = os_args(&[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ]);
        let diagnostics = self.run_checked("status", &args)?;
        parse_status(&diagnostics.stdout).map_err(|message| GitError::UnexpectedOutput {
            operation: "status",
            message,
            diagnostics: Box::new(diagnostics.clone()),
        })
    }

    pub fn stage_documents<P: AsRef<Path>>(&self, paths: &[P]) -> Result<StageOutcome, GitError> {
        self.require_main_branch()?;
        if paths.is_empty() {
            return Err(GitError::InvalidArgument {
                name: "paths",
                reason: "must contain at least one document path",
            });
        }

        let mut validated = Vec::with_capacity(paths.len());
        let mut missing = Vec::new();
        for path in paths {
            let path = path.as_ref();
            validate_relative_path(path)?;
            if !self.validate_for_staging(path)? {
                missing.push(path.to_path_buf());
            }
            validated.push(path.to_path_buf());
        }

        if !missing.is_empty() {
            self.check_missing_paths_are_not_directories(&missing)?;
        }

        let mut args = os_args(&["--literal-pathspecs", "add", "--"]);
        args.extend(validated.iter().cloned().map(OsString::from));
        let diagnostics = self.run_checked("stage_documents", &args)?;
        Ok(StageOutcome {
            paths: validated,
            diagnostics,
        })
    }

    fn validate_for_staging(&self, path: &Path) -> Result<bool, GitError> {
        let components: Vec<&OsStr> = path
            .components()
            .map(|component| match component {
                Component::Normal(name) => name,
                _ => unreachable!("path was validated as relative and normalized"),
            })
            .collect();
        let last_index = components.len() - 1;
        let mut prefix = self.root.clone();
        for (index, component) in components.iter().enumerate() {
            prefix.push(component);
            match fs::symlink_metadata(&prefix) {
                Ok(metadata) => {
                    if index < last_index {
                        if metadata.file_type().is_symlink() {
                            return Err(GitError::InvalidPath {
                                path: path.to_path_buf(),
                                reason: "path traverses a symlink",
                            });
                        }
                        if !metadata.is_dir() {
                            return Err(GitError::InvalidPath {
                                path: path.to_path_buf(),
                                reason: "a parent path component is not a directory",
                            });
                        }
                    } else if metadata.is_dir() {
                        return Err(GitError::InvalidPath {
                            path: path.to_path_buf(),
                            reason: "directories cannot be staged; pass exact document paths",
                        });
                    } else if !metadata.file_type().is_file() {
                        let reason = if metadata.file_type().is_symlink() {
                            "final path is a symlink; only regular files can be staged"
                        } else {
                            "final path is not a regular file"
                        };
                        return Err(GitError::InvalidPath {
                            path: path.to_path_buf(),
                            reason,
                        });
                    }
                    if index == last_index {
                        return Ok(true);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
                Err(_) => {
                    return Err(GitError::InvalidPath {
                        path: path.to_path_buf(),
                        reason: "cannot inspect path in the worktree",
                    });
                }
            }
        }
        Ok(false)
    }

    fn check_missing_paths_are_not_directories(&self, missing: &[PathBuf]) -> Result<(), GitError> {
        let mut args = os_args(&["--literal-pathspecs", "ls-files", "-z", "--"]);
        args.extend(missing.iter().cloned().map(OsString::from));
        let diagnostics = self.run_checked("check_missing_paths", &args)?;
        let mut indexed = Vec::new();
        for record in diagnostics.stdout.split(|byte| *byte == 0) {
            if record.is_empty() {
                continue;
            }
            indexed.push(git_bytes_to_path(record).map_err(|message| {
                GitError::UnexpectedOutput {
                    operation: "check_missing_paths",
                    message,
                    diagnostics: Box::new(diagnostics.clone()),
                }
            })?);
        }
        for path in missing {
            if indexed
                .iter()
                .any(|indexed_path| indexed_path != path && indexed_path.starts_with(path))
            {
                return Err(GitError::InvalidPath {
                    path: path.clone(),
                    reason: "path matches directory entries; pass exact document paths",
                });
            }
        }
        Ok(())
    }

    pub fn commit_signed(&self, message: &str) -> Result<CommitOutcome, GitError> {
        self.require_main_branch()?;
        if self.merge_head()?.is_some() {
            return Err(GitError::MergeInProgress);
        }
        let conflicts = self.conflicts()?;
        if !conflicts.is_empty() {
            return Err(GitError::UnmergedPaths(conflict_paths(&conflicts)));
        }
        validate_commit_message(message)?;

        let args = vec![
            OsString::from("commit"),
            OsString::from("-S"),
            OsString::from("-m"),
            OsString::from(message),
        ];
        let diagnostics = self.run_checked("commit_signed", &args)?;
        let commit = self.resolve_revision("HEAD")?;
        Ok(CommitOutcome {
            commit,
            branch: MAIN_BRANCH.to_owned(),
            diagnostics,
        })
    }

    pub fn verify_commit_signature(&self, revision: &str) -> Result<CommitSignature, GitError> {
        validate_revision(revision)?;
        let commit = self.resolve_revision(revision)?;

        let log_args = vec![
            OsString::from("log"),
            OsString::from("-1"),
            OsString::from("--no-show-signature"),
            OsString::from("--format=%H%x00%G?%x00%GS%x00%GK%x00%GF"),
            OsString::from(&commit),
            OsString::from("--"),
        ];
        let log_diagnostics = self.run_checked("verify_signature", &log_args)?;
        let fields = parse_signature_fields(&log_diagnostics.stdout).map_err(|message| {
            GitError::UnexpectedOutput {
                operation: "verify_signature",
                message,
                diagnostics: Box::new(log_diagnostics.clone()),
            }
        })?;
        if fields.commit != commit {
            return Err(GitError::UnexpectedOutput {
                operation: "verify_signature",
                message: format!(
                    "Git reported commit {} while inspecting {}",
                    fields.commit, commit
                ),
                diagnostics: Box::new(log_diagnostics),
            });
        }

        let object_args = vec![
            OsString::from("cat-file"),
            OsString::from("commit"),
            OsString::from(&commit),
        ];
        let object_diagnostics = self.run_checked("inspect_signature", &object_args)?;
        let format = parse_signature_format(&object_diagnostics.stdout).map_err(|message| {
            GitError::UnexpectedOutput {
                operation: "inspect_signature",
                message,
                diagnostics: Box::new(object_diagnostics.clone()),
            }
        })?;

        let diagnostics = if format.is_none() && fields.status == SignatureStatus::NoSignature {
            log_diagnostics
        } else {
            let verify_args = vec![
                OsString::from("verify-commit"),
                OsString::from("--raw"),
                OsString::from(&commit),
            ];
            self.run("verify_commit", &verify_args)?.diagnostics
        };

        Ok(CommitSignature {
            commit: fields.commit,
            format,
            status: fields.status,
            signer: fields.signer,
            key: fields.key,
            fingerprint: fields.fingerprint,
            diagnostics,
        })
    }

    pub fn fetch(&self, remote: &str) -> Result<FetchOutcome, GitError> {
        validate_remote_name(remote)?;
        let tracking_ref = tracking_main_ref(remote);
        let refspec = format!("+refs/heads/main:{tracking_ref}");
        let args = vec![
            OsString::from("fetch"),
            OsString::from("--no-tags"),
            OsString::from("--no-prune"),
            OsString::from("--no-recurse-submodules"),
            OsString::from(remote),
            OsString::from(refspec),
        ];
        let diagnostics = self.run_checked("fetch", &args)?;
        let commit = self.resolve_ref_commit("fetch", &tracking_ref)?;
        Ok(FetchOutcome {
            remote: remote.to_owned(),
            tracking_ref,
            commit,
            diagnostics,
        })
    }

    pub fn push_main(&self, remote: &str) -> Result<PushOutcome, GitError> {
        self.require_main_branch()?;
        validate_remote_name(remote)?;
        if self.merge_head()?.is_some() {
            return Err(GitError::MergeInProgress);
        }
        let conflicts = self.conflicts()?;
        if !conflicts.is_empty() {
            return Err(GitError::UnmergedPaths(conflict_paths(&conflicts)));
        }

        let args = vec![
            OsString::from("push"),
            OsString::from("--porcelain"),
            OsString::from("--no-tags"),
            OsString::from("--no-follow-tags"),
            OsString::from("--no-force"),
            OsString::from("--no-mirror"),
            OsString::from(remote),
            OsString::from(MAIN_REFSPEC),
        ];
        let diagnostics = self.run_checked("push_main", &args)?;
        let (status, summary) = parse_push_output(&diagnostics.stdout).map_err(|message| {
            GitError::UnexpectedOutput {
                operation: "push_main",
                message,
                diagnostics: Box::new(diagnostics.clone()),
            }
        })?;
        Ok(PushOutcome {
            remote: remote.to_owned(),
            refspec: MAIN_REFSPEC.to_owned(),
            status,
            summary,
            diagnostics,
        })
    }

    pub fn merge_fetched_main(&self, remote: &str) -> Result<MergeOutcome, GitError> {
        self.require_main_branch()?;
        validate_remote_name(remote)?;
        if self.merge_head()?.is_some() {
            return Err(GitError::MergeInProgress);
        }
        let conflicts = self.conflicts()?;
        if !conflicts.is_empty() {
            return Err(GitError::UnmergedPaths(conflict_paths(&conflicts)));
        }

        let tracking_ref = tracking_main_ref(remote);
        let target_commit = self.resolve_ref_commit("merge_fetched_main", &tracking_ref)?;
        let previous = self.resolve_head_optional()?;
        let args = vec![
            OsString::from("merge"),
            OsString::from("--no-edit"),
            OsString::from("-S"),
            OsString::from("--no-autostash"),
            OsString::from("--"),
            OsString::from(&target_commit),
        ];
        let output = self.run("merge_fetched_main", &args)?;
        if output.success {
            let commit = self.resolve_revision("HEAD")?;
            let diagnostics = output.diagnostics;
            if previous.as_deref() == Some(commit.as_str()) {
                Ok(MergeOutcome::UpToDate {
                    commit,
                    diagnostics,
                })
            } else if commit == target_commit {
                Ok(MergeOutcome::FastForward {
                    previous,
                    commit,
                    diagnostics,
                })
            } else {
                Ok(MergeOutcome::Merged {
                    previous,
                    commit,
                    diagnostics,
                })
            }
        } else {
            let conflicts = self.conflicts()?;
            if conflicts.is_empty() {
                Err(GitError::CommandFailed(Box::new(output.diagnostics)))
            } else {
                Ok(MergeOutcome::Conflicts {
                    conflicts,
                    diagnostics: output.diagnostics,
                })
            }
        }
    }

    pub fn fetch_and_merge_main(&self, remote: &str) -> Result<MergeOutcome, GitError> {
        self.require_main_branch()?;
        validate_remote_name(remote)?;
        if self.merge_head()?.is_some() {
            return Err(GitError::MergeInProgress);
        }
        let conflicts = self.conflicts()?;
        if !conflicts.is_empty() {
            return Err(GitError::UnmergedPaths(conflict_paths(&conflicts)));
        }
        self.fetch(remote)?;
        self.merge_fetched_main(remote)
    }

    fn guarded_merge_commits(
        &self,
        expected_head: &str,
        target: &str,
    ) -> Result<(String, String), GitError> {
        self.require_main_branch()?;
        if self.merge_head()?.is_some() {
            return Err(GitError::MergeInProgress);
        }
        let conflicts = self.conflicts()?;
        if !conflicts.is_empty() {
            return Err(GitError::UnmergedPaths(conflict_paths(&conflicts)));
        }

        let expected_commit = self.resolve_revision(expected_head)?;
        let target_commit = self.resolve_revision(target)?;
        let previous = self.resolve_head_optional()?;
        if previous.as_deref() != Some(expected_commit.as_str()) {
            return Err(GitError::HeadMismatch {
                expected: expected_commit,
                actual: previous,
            });
        }
        Ok((expected_commit, target_commit))
    }

    pub fn fast_forward_main(
        &self,
        expected_head: &str,
        target: &str,
    ) -> Result<FastForwardOutcome, GitError> {
        let (expected_commit, target_commit) = self.guarded_merge_commits(expected_head, target)?;
        if target_commit == expected_commit
            || self.merge_base(&expected_commit, &target_commit)? != expected_commit
        {
            return Err(GitError::NotFastForward {
                expected: expected_commit,
                target: target_commit,
            });
        }

        let args = vec![
            OsString::from("merge"),
            OsString::from("--ff-only"),
            OsString::from("--no-edit"),
            OsString::from("--no-autostash"),
            OsString::from("--"),
            OsString::from(&target_commit),
        ];
        let diagnostics = self.run_checked("fast_forward_main", &args)?;
        let commit = self.resolve_revision("HEAD")?;
        if commit != target_commit {
            return Err(GitError::UnexpectedOutput {
                operation: "fast_forward_main",
                message: format!(
                    "fast-forward ended at {commit} instead of target {target_commit}"
                ),
                diagnostics: Box::new(diagnostics),
            });
        }
        Ok(FastForwardOutcome {
            previous: expected_commit,
            commit,
            diagnostics,
        })
    }

    pub fn begin_merge_main(
        &self,
        expected_head: &str,
        target: &str,
    ) -> Result<PreparedMerge, GitError> {
        let (expected_commit, target_commit) = self.guarded_merge_commits(expected_head, target)?;
        let args = vec![
            OsString::from("merge"),
            OsString::from("--no-commit"),
            OsString::from("--no-ff"),
            OsString::from("--no-edit"),
            OsString::from("--no-autostash"),
            OsString::from("--"),
            OsString::from(&target_commit),
        ];
        let output = self.run("begin_merge_main", &args)?;

        if let Some(merge_head) = self.merge_head()? {
            if merge_head != target_commit {
                let _ = self.abort_merge();
                return Err(GitError::UnexpectedOutput {
                    operation: "begin_merge_main",
                    message: format!(
                        "MERGE_HEAD {merge_head} does not match target {target_commit}"
                    ),
                    diagnostics: Box::new(output.diagnostics),
                });
            }
            let ours = self.resolve_revision("HEAD")?;
            if ours != expected_commit {
                let _ = self.abort_merge();
                return Err(GitError::HeadMismatch {
                    expected: expected_commit,
                    actual: Some(ours),
                });
            }
            let base = self.merge_base(&ours, &merge_head)?;
            let conflicts = self.conflicts()?;
            if conflicts.is_empty() {
                Ok(PreparedMerge::Prepared {
                    ours,
                    theirs: merge_head,
                    base,
                    diagnostics: output.diagnostics,
                })
            } else {
                Ok(PreparedMerge::Conflicts {
                    ours,
                    theirs: merge_head,
                    base,
                    conflicts,
                    diagnostics: output.diagnostics,
                })
            }
        } else if output.success {
            let commit = self.resolve_revision("HEAD")?;
            if commit == expected_commit {
                Ok(PreparedMerge::UpToDate {
                    commit,
                    diagnostics: output.diagnostics,
                })
            } else {
                Err(GitError::UnexpectedOutput {
                    operation: "begin_merge_main",
                    message: format!(
                        "merge completed without MERGE_HEAD at unexpected commit {commit}"
                    ),
                    diagnostics: Box::new(output.diagnostics),
                })
            }
        } else {
            Err(GitError::CommandFailed(Box::new(output.diagnostics)))
        }
    }

    pub fn begin_merge_fetched_main(&self, remote: &str) -> Result<PreparedMerge, GitError> {
        self.require_main_branch()?;
        validate_remote_name(remote)?;
        if self.merge_head()?.is_some() {
            return Err(GitError::MergeInProgress);
        }
        let conflicts = self.conflicts()?;
        if !conflicts.is_empty() {
            return Err(GitError::UnmergedPaths(conflict_paths(&conflicts)));
        }

        let fetched = self.fetch(remote)?;
        let previous = self.resolve_head_optional()?;
        let Some(previous_commit) = previous else {
            return Err(GitError::UnexpectedOutput {
                operation: "begin_merge_fetched_main",
                message: "cannot begin a merge on an unborn main branch".to_owned(),
                diagnostics: Box::new(fetched.diagnostics),
            });
        };
        let base = self.merge_base(&previous_commit, &fetched.commit)?;
        if base == previous_commit && fetched.commit != previous_commit {
            let outcome = self.fast_forward_main(&previous_commit, &fetched.commit)?;
            Ok(PreparedMerge::FastForward {
                previous: Some(outcome.previous),
                commit: outcome.commit,
                diagnostics: outcome.diagnostics,
            })
        } else {
            self.begin_merge_main(&previous_commit, &fetched.commit)
        }
    }

    pub fn merge_head(&self) -> Result<Option<String>, GitError> {
        let args = os_args(&["rev-parse", "--verify", "--quiet", "MERGE_HEAD^{commit}"]);
        let output = self.run("merge_head", &args)?;
        if output.success {
            let commit = utf8_trimmed("merge_head", &output.diagnostics)?;
            if commit.is_empty() {
                return Err(GitError::UnexpectedOutput {
                    operation: "merge_head",
                    message: "empty MERGE_HEAD id".to_owned(),
                    diagnostics: Box::new(output.diagnostics),
                });
            }
            Ok(Some(commit))
        } else if output.diagnostics.exit_code == Some(1) {
            Ok(None)
        } else {
            Err(GitError::CommandFailed(Box::new(output.diagnostics)))
        }
    }

    pub fn merge_in_progress(&self) -> Result<bool, GitError> {
        Ok(self.merge_head()?.is_some())
    }

    pub fn conflicts(&self) -> Result<Vec<ConflictEntry>, GitError> {
        let args = os_args(&["ls-files", "-u", "-z"]);
        let diagnostics = self.run_checked("conflicts", &args)?;
        parse_conflicts(&diagnostics.stdout).map_err(|message| GitError::UnexpectedOutput {
            operation: "conflicts",
            message,
            diagnostics: Box::new(diagnostics.clone()),
        })
    }

    pub fn abort_merge(&self) -> Result<AbortOutcome, GitError> {
        self.require_main_branch()?;
        if self.merge_head()?.is_none() {
            return Err(GitError::NoMergeInProgress);
        }
        let diagnostics = self.run_checked("abort_merge", &os_args(&["merge", "--abort"]))?;
        Ok(AbortOutcome { diagnostics })
    }

    pub fn continue_merge(&self) -> Result<CommitOutcome, GitError> {
        self.require_main_branch()?;
        if self.merge_head()?.is_none() {
            return Err(GitError::NoMergeInProgress);
        }
        let conflicts = self.conflicts()?;
        if !conflicts.is_empty() {
            return Err(GitError::UnmergedPaths(conflict_paths(&conflicts)));
        }
        let args = os_args(&["commit", "--no-edit", "-S"]);
        let diagnostics = self.run_checked("continue_merge", &args)?;
        let commit = self.resolve_revision("HEAD")?;
        Ok(CommitOutcome {
            commit,
            branch: MAIN_BRANCH.to_owned(),
            diagnostics,
        })
    }

    pub fn read_document_bytes(
        &self,
        revision: &str,
        path: impl AsRef<Path>,
    ) -> Result<Vec<u8>, GitError> {
        validate_revision(revision)?;
        let path = path.as_ref();
        validate_relative_path(path)?;
        let commit = self.resolve_revision(revision)?;

        let tree_args = vec![
            OsString::from("--literal-pathspecs"),
            OsString::from("ls-tree"),
            OsString::from("-z"),
            OsString::from(&commit),
            OsString::from("--"),
            path.as_os_str().to_os_string(),
        ];
        let tree_diagnostics = self.run_checked("inspect_document_entry", &tree_args)?;
        let entries = parse_tree_entries(&tree_diagnostics.stdout).map_err(|message| {
            GitError::UnexpectedOutput {
                operation: "inspect_document_entry",
                message,
                diagnostics: Box::new(tree_diagnostics.clone()),
            }
        })?;
        if entries.is_empty() {
            return Err(GitError::InvalidPath {
                path: path.to_path_buf(),
                reason: "historical entry does not exist at this revision",
            });
        }
        if entries.len() != 1 {
            return Err(GitError::UnexpectedOutput {
                operation: "inspect_document_entry",
                message: format!(
                    "expected one tree entry for {}, found {}",
                    path.display(),
                    entries.len()
                ),
                diagnostics: Box::new(tree_diagnostics),
            });
        }
        let entry = &entries[0];
        if entry.path.as_path() != path {
            return Err(GitError::UnexpectedOutput {
                operation: "inspect_document_entry",
                message: format!(
                    "tree entry path {} does not match requested path {}",
                    entry.path.display(),
                    path.display()
                ),
                diagnostics: Box::new(tree_diagnostics),
            });
        }
        if !matches!(
            (entry.mode.as_str(), entry.kind.as_str()),
            ("100644", "blob") | ("100755", "blob")
        ) {
            let reason = match (entry.mode.as_str(), entry.kind.as_str()) {
                ("120000", _) => "historical entry is a symlink",
                ("160000", _) => "historical entry is a gitlink",
                (_, "tree") | ("040000", _) => "historical entry is a directory tree",
                _ => "historical entry is not a regular file",
            };
            return Err(GitError::InvalidPath {
                path: path.to_path_buf(),
                reason,
            });
        }

        let args = vec![
            OsString::from("cat-file"),
            OsString::from("blob"),
            OsString::from(&entry.object),
        ];
        let diagnostics = self.run_checked("read_document_bytes", &args)?;
        Ok(diagnostics.stdout)
    }

    pub fn resolve_revision(&self, revision: &str) -> Result<String, GitError> {
        validate_revision(revision)?;
        self.resolve_validated_revision(revision)
    }

    fn resolve_validated_revision(&self, revision: &str) -> Result<String, GitError> {
        let spec = format!("{revision}^{{commit}}");
        let args = vec![
            OsString::from("rev-parse"),
            OsString::from("--verify"),
            OsString::from(spec),
        ];
        let diagnostics = self.run_checked("resolve_revision", &args)?;
        let commit = utf8_trimmed("resolve_revision", &diagnostics)?;
        if commit.is_empty() || commit.bytes().any(|byte| byte.is_ascii_whitespace()) {
            return Err(GitError::UnexpectedOutput {
                operation: "resolve_revision",
                message: "invalid commit id output".to_owned(),
                diagnostics: Box::new(diagnostics),
            });
        }
        Ok(commit)
    }

    pub fn merge_base(&self, left: &str, right: &str) -> Result<String, GitError> {
        validate_revision(left)?;
        validate_revision(right)?;
        let left_commit = self.resolve_validated_revision(left)?;
        let right_commit = self.resolve_validated_revision(right)?;
        let args = vec![
            OsString::from("merge-base"),
            OsString::from(&left_commit),
            OsString::from(&right_commit),
        ];
        let diagnostics = self.run_checked("merge_base", &args)?;
        let base = utf8_trimmed("merge_base", &diagnostics)?;
        if base.is_empty() || base.bytes().any(|byte| byte.is_ascii_whitespace()) {
            return Err(GitError::UnexpectedOutput {
                operation: "merge_base",
                message: "invalid merge-base commit id output".to_owned(),
                diagnostics: Box::new(diagnostics),
            });
        }
        Ok(base)
    }

    fn resolve_ref_commit(
        &self,
        operation: &'static str,
        refname: &str,
    ) -> Result<String, GitError> {
        let spec = format!("{refname}^{{commit}}");
        let args = vec![
            OsString::from("rev-parse"),
            OsString::from("--verify"),
            OsString::from(spec),
        ];
        let diagnostics = self.run_checked(operation, &args)?;
        let commit = utf8_trimmed(operation, &diagnostics)?;
        if commit.is_empty() || commit.bytes().any(|byte| byte.is_ascii_whitespace()) {
            return Err(GitError::UnexpectedOutput {
                operation,
                message: "invalid commit id output".to_owned(),
                diagnostics: Box::new(diagnostics),
            });
        }
        Ok(commit)
    }

    fn resolve_head_optional(&self) -> Result<Option<String>, GitError> {
        let args = os_args(&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]);
        let output = self.run("resolve_head", &args)?;
        if output.success {
            let commit = utf8_trimmed("resolve_head", &output.diagnostics)?;
            if commit.is_empty() || commit.bytes().any(|byte| byte.is_ascii_whitespace()) {
                return Err(GitError::UnexpectedOutput {
                    operation: "resolve_head",
                    message: "invalid commit id output".to_owned(),
                    diagnostics: Box::new(output.diagnostics),
                });
            }
            Ok(Some(commit))
        } else if output.diagnostics.exit_code == Some(1) {
            Ok(None)
        } else {
            Err(GitError::CommandFailed(Box::new(output.diagnostics)))
        }
    }
}

fn utf8_trimmed(
    operation: &'static str,
    diagnostics: &CommandDiagnostics,
) -> Result<String, GitError> {
    match std::str::from_utf8(trim_trailing_line_end(&diagnostics.stdout)) {
        Ok(text) => Ok(text.to_owned()),
        Err(_) => Err(GitError::UnexpectedOutput {
            operation,
            message: "Git output is not UTF-8".to_owned(),
            diagnostics: Box::new(diagnostics.clone()),
        }),
    }
}

#[derive(Debug)]
struct TreeEntry {
    mode: String,
    kind: String,
    object: String,
    path: PathBuf,
}

fn parse_tree_entries(output: &[u8]) -> Result<Vec<TreeEntry>, String> {
    let mut entries = Vec::new();
    for record in output.split(|byte| *byte == 0) {
        if record.is_empty() {
            continue;
        }
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(|| format!("malformed ls-tree entry: {:?}", record))?;
        let (meta, path) = record.split_at(tab);
        let path = &path[1..];
        let mut fields = meta.split(|byte| *byte == b' ');
        let mode = fields
            .next()
            .ok_or_else(|| "missing tree entry mode".to_owned())?;
        let kind = fields
            .next()
            .ok_or_else(|| "missing tree entry type".to_owned())?;
        let object = fields
            .next()
            .ok_or_else(|| "missing tree entry object".to_owned())?;
        if fields.next().is_some() {
            return Err(format!("extra fields in ls-tree entry: {:?}", record));
        }
        if path.is_empty() {
            return Err("empty path in ls-tree entry".to_owned());
        }
        entries.push(TreeEntry {
            mode: std::str::from_utf8(mode)
                .map_err(|_| "tree entry mode is not UTF-8".to_owned())?
                .to_owned(),
            kind: std::str::from_utf8(kind)
                .map_err(|_| "tree entry type is not UTF-8".to_owned())?
                .to_owned(),
            object: std::str::from_utf8(object)
                .map_err(|_| "tree entry object is not UTF-8".to_owned())?
                .to_owned(),
            path: git_bytes_to_path(path)?,
        });
    }
    Ok(entries)
}

fn conflict_paths(conflicts: &[ConflictEntry]) -> Vec<PathBuf> {
    conflicts
        .iter()
        .map(|conflict| conflict.path.clone())
        .collect()
}

fn validate_revision(revision: &str) -> Result<(), GitError> {
    if revision.is_empty() {
        return Err(GitError::InvalidArgument {
            name: "revision",
            reason: "must not be empty",
        });
    }
    if revision.starts_with('-') {
        return Err(GitError::InvalidArgument {
            name: "revision",
            reason: "must not start with '-'",
        });
    }
    if revision
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace() || ch == ':')
    {
        return Err(GitError::InvalidArgument {
            name: "revision",
            reason: "must not contain whitespace, control characters, or ':'",
        });
    }
    if revision.contains("..") {
        return Err(GitError::InvalidArgument {
            name: "revision",
            reason: "must name one revision, not a range",
        });
    }
    Ok(())
}

fn validate_commit_message(message: &str) -> Result<(), GitError> {
    if message.is_empty() {
        return Err(GitError::InvalidArgument {
            name: "message",
            reason: "must not be empty",
        });
    }
    if message.contains('\0') {
        return Err(GitError::InvalidArgument {
            name: "message",
            reason: "must not contain NUL",
        });
    }
    Ok(())
}

fn validate_remote_name(remote: &str) -> Result<(), GitError> {
    if remote.is_empty() {
        return Err(GitError::InvalidArgument {
            name: "remote",
            reason: "must not be empty",
        });
    }
    if remote.starts_with('-') {
        return Err(GitError::InvalidArgument {
            name: "remote",
            reason: "must not start with '-'",
        });
    }
    if !remote
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(GitError::InvalidArgument {
            name: "remote",
            reason: "must contain only ASCII letters, digits, '.', '_', or '-'",
        });
    }
    Ok(())
}

fn tracking_main_ref(remote: &str) -> String {
    format!("refs/remotes/{remote}/main")
}

fn validate_relative_path(path: &Path) -> Result<(), GitError> {
    if path.as_os_str().is_empty() {
        return Err(GitError::InvalidPath {
            path: path.to_path_buf(),
            reason: "must not be empty",
        });
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        if path.as_os_str().as_bytes().ends_with(b"/") {
            return Err(GitError::InvalidPath {
                path: path.to_path_buf(),
                reason: "must name an exact document, not a directory",
            });
        }
    }
    #[cfg(not(unix))]
    {
        let text = path.to_string_lossy();
        if text.ends_with('/') || text.ends_with('\\') {
            return Err(GitError::InvalidPath {
                path: path.to_path_buf(),
                reason: "must name an exact document, not a directory",
            });
        }
    }

    let mut has_normal = false;
    for component in path.components() {
        match component {
            Component::Normal(name) => {
                if name
                    .to_str()
                    .is_some_and(|text| text.eq_ignore_ascii_case(".git"))
                {
                    return Err(GitError::InvalidPath {
                        path: path.to_path_buf(),
                        reason: "must not contain a .git component",
                    });
                }
                has_normal = true;
            }
            Component::CurDir => {
                return Err(GitError::InvalidPath {
                    path: path.to_path_buf(),
                    reason: "must not contain '.' components",
                });
            }
            Component::ParentDir => {
                return Err(GitError::InvalidPath {
                    path: path.to_path_buf(),
                    reason: "must not contain '..' components",
                });
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(GitError::InvalidPath {
                    path: path.to_path_buf(),
                    reason: "must be relative to the repository root",
                });
            }
        }
    }
    if !has_normal {
        return Err(GitError::InvalidPath {
            path: path.to_path_buf(),
            reason: "must name a document",
        });
    }
    Ok(())
}

fn parse_push_output(output: &[u8]) -> Result<(PushStatus, String), String> {
    let mut update: Option<(PushStatus, String)> = None;
    for raw_line in output.split(|byte| *byte == b'\n') {
        let line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if line.is_empty() || line.starts_with(b"To ") || line == b"Done" {
            continue;
        }
        let mut parts = line.splitn(3, |byte| *byte == b'\t');
        let flag = parts
            .next()
            .ok_or_else(|| "missing push porcelain flag".to_owned())?;
        let refspec = parts
            .next()
            .ok_or_else(|| "missing push porcelain refspec".to_owned())?;
        let summary = parts.next().unwrap_or(b"");
        if flag.len() != 1 {
            return Err(format!(
                "malformed push porcelain line: {}",
                String::from_utf8_lossy(line)
            ));
        }
        if refspec != MAIN_REFSPEC.as_bytes() {
            return Err(format!(
                "unexpected ref reported by push: {}",
                String::from_utf8_lossy(refspec)
            ));
        }
        if update.is_some() {
            return Err("multiple ref updates reported by push".to_owned());
        }
        let status = match flag[0] {
            b' ' => PushStatus::FastForward,
            b'*' => PushStatus::NewBranch,
            b'=' => PushStatus::UpToDate,
            b'+' => return Err("Git reported a forced update".to_owned()),
            b'-' => return Err("Git reported a deletion".to_owned()),
            b'!' => return Err("Git reported a rejected update".to_owned()),
            other => return Err(format!("unexpected push flag {:?}", other as char)),
        };
        update = Some((status, String::from_utf8_lossy(summary).into_owned()));
    }
    update.ok_or_else(|| "push porcelain output omitted the main ref update".to_owned())
}
