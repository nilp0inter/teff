use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::error::{CommandDiagnostics, GitError};

pub(crate) struct RawOutput {
    pub success: bool,
    pub diagnostics: CommandDiagnostics,
}

impl RawOutput {
    pub(crate) fn checked(self) -> Result<CommandDiagnostics, GitError> {
        if self.success {
            Ok(self.diagnostics)
        } else {
            Err(GitError::CommandFailed(Box::new(self.diagnostics)))
        }
    }
}

const REPOSITORY_ENV_VARS: [&str; 9] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
];

pub(crate) fn run_git(
    cwd: &Path,
    env: &[(OsString, OsString)],
    operation: &'static str,
    args: &[OsString],
) -> Result<RawOutput, GitError> {
    let mut command = Command::new("git");
    command
        .arg("--no-pager")
        .current_dir(cwd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for key in REPOSITORY_ENV_VARS {
        command.env_remove(key);
    }
    command.envs(
        env.iter()
            .map(|(key, value)| (key.as_os_str(), value.as_os_str())),
    );

    let output = command
        .output()
        .map_err(|source| GitError::Spawn { operation, source })?;
    let exit_code = output.status.code();
    let mut argv = Vec::with_capacity(args.len() + 2);
    argv.push("git".to_owned());
    argv.push("--no-pager".to_owned());
    argv.extend(args.iter().map(|arg| arg.to_string_lossy().into_owned()));
    let success = output.status.success();
    Ok(RawOutput {
        success,
        diagnostics: CommandDiagnostics {
            operation,
            argv,
            exit_code,
            stdout: output.stdout,
            stderr: output.stderr,
        },
    })
}

pub(crate) fn os_args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}
