//! Workspace discovery, document creation, Git metadata queries, and live file
//! watching for the desktop UI.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use teff_service::{ContentToken, DocumentView, ServiceError, TeffService};

use crate::error::CommandError;

const MAX_SCAN_DEPTH: usize = 10;
const MAX_SCAN_ENTRIES: usize = 500;
const MAX_INSPECTED_DOCS: usize = 200;

const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".direnv",
    ".vscode",
    ".idea",
    "node_modules",
    "target",
    "dist",
    "build",
    "__pycache__",
];

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceFileEntry {
    pub path: String,
    pub relative_path: String,
    pub name: String,
    pub is_dir: bool,
    pub open_discussions: usize,
    pub pending_suggestions: usize,
    pub has_desync: bool,
    pub valid: bool,
    pub ambiguous: bool,
    pub inspected: bool,
    pub modified_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceListing {
    pub root: String,
    pub name: String,
    pub repo_root: Option<String>,
    pub entries: Vec<WorkspaceFileEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitIdentityView {
    pub name: Option<String>,
    pub email: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitCommitSummary {
    pub sha: String,
    pub short_sha: String,
    pub author: String,
    pub relative_date: String,
    pub subject: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DocumentFingerprint {
    pub path: String,
    pub content_token: String,
    pub modified_ms: Option<u64>,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DocumentChangedPayload {
    pub path: String,
    pub content_token: String,
}

#[derive(Debug, Clone, Default)]
struct WatchTarget {
    path: Option<PathBuf>,
    last_token: Option<String>,
}

/// Lightweight mtime+token file watcher that stays resilient across atomic
/// rename writes (where path-bound inotify handles can detach) and requires no
/// OS watch-limit quota.
#[derive(Clone, Default)]
pub struct DocumentWatcher {
    state: Arc<Mutex<WatchTarget>>,
}

impl DocumentWatcher {
    pub fn spawn(&self, app: AppHandle) {
        let state = Arc::clone(&self.state);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(700));
                let snapshot = {
                    let guard = match state.lock() {
                        Ok(guard) => guard,
                        Err(_) => continue,
                    };
                    (guard.path.clone(), guard.last_token.clone())
                };
                let Some(path) = snapshot.0 else {
                    continue;
                };
                let Ok(bytes) = fs::read(&path) else {
                    continue;
                };
                let token = ContentToken::from_bytes(&bytes).as_str().to_owned();
                let changed = {
                    let mut guard = match state.lock() {
                        Ok(guard) => guard,
                        Err(_) => continue,
                    };
                    if guard.path.as_ref() != Some(&path)
                        || guard.last_token.as_deref() == Some(token.as_str())
                    {
                        false
                    } else {
                        guard.last_token = Some(token.clone());
                        snapshot.1.is_some()
                    }
                };
                if changed {
                    let _ = app.emit(
                        "teff://document-changed",
                        DocumentChangedPayload {
                            path: normalize_path_string(&path),
                            content_token: token,
                        },
                    );
                }
            }
        });
    }

    pub fn set_target(&self, path: Option<PathBuf>, known_token: Option<String>) {
        if let Ok(mut guard) = self.state.lock() {
            guard.path = path;
            guard.last_token = known_token;
        }
    }
}

fn normalize_path_string(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

fn modified_ms(metadata: &fs::Metadata) -> Option<u64> {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
}

fn is_markdown_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

fn should_skip_dir(name: &str) -> bool {
    name.starts_with('.') || IGNORED_DIRS.contains(&name)
}

fn validate_no_parent_traversal(path: &Path) -> Result<(), CommandError> {
    for component in path.components() {
        if matches!(component, Component::ParentDir) {
            return Err(CommandError::new(
                "invalid_path",
                "Path must not contain parent directory ('..') segments.",
            ));
        }
    }
    Ok(())
}

pub fn default_workspace_path_impl() -> Result<Option<String>, CommandError> {
    let cwd = std::env::current_dir()
        .map_err(|err| CommandError::new("io_error", format!("Cannot read current dir: {err}")))?;
    if !cwd.is_dir() {
        return Ok(None);
    }
    if let Ok(git) = teff_git::Git::open(&cwd) {
        return Ok(Some(normalize_path_string(git.root())));
    }
    Ok(Some(normalize_path_string(&cwd)))
}

pub fn list_workspace_files_impl(root: &str) -> Result<WorkspaceListing, CommandError> {
    let trimmed = root.trim();
    if trimmed.is_empty() {
        return Err(CommandError::new(
            "invalid_path",
            "Workspace folder path is empty.",
        ));
    }
    let root_path = fs::canonicalize(trimmed).map_err(|err| {
        CommandError::new(
            "io_error",
            format!("Cannot open workspace folder '{trimmed}': {err}"),
        )
    })?;
    if !root_path.is_dir() {
        return Err(CommandError::new(
            "invalid_path",
            format!("Workspace path is not a directory: {trimmed}"),
        ));
    }

    let repo_root = teff_git::Git::open(&root_path)
        .ok()
        .map(|git| normalize_path_string(git.root()));
    let name = root_path
        .file_name()
        .and_then(|value| value.to_str())
        .map(str::to_owned)
        .unwrap_or_else(|| normalize_path_string(&root_path));

    let mut entries = Vec::new();
    let mut inspected_docs = 0usize;
    scan_dir(&root_path, &root_path, 0, &mut entries, &mut inspected_docs);

    Ok(WorkspaceListing {
        root: normalize_path_string(&root_path),
        name,
        repo_root,
        entries,
    })
}

fn scan_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    entries: &mut Vec<WorkspaceFileEntry>,
    inspected_docs: &mut usize,
) {
    if depth > MAX_SCAN_DEPTH || entries.len() >= MAX_SCAN_ENTRIES {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };

    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if file_type.is_dir() {
            if !should_skip_dir(&name) {
                dirs.push((name, path));
            }
        } else if file_type.is_file() && !name.starts_with('.') && is_markdown_file(&path) {
            files.push((name, path));
        }
    }

    dirs.sort_by_key(|entry| entry.0.to_lowercase());
    files.sort_by_key(|entry| entry.0.to_lowercase());

    for (name, path) in dirs {
        if entries.len() >= MAX_SCAN_ENTRIES {
            break;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let mod_ms = fs::metadata(&path).ok().and_then(|m| modified_ms(&m));
        entries.push(WorkspaceFileEntry {
            path: normalize_path_string(&path),
            relative_path: normalize_path_string(rel),
            name,
            is_dir: true,
            open_discussions: 0,
            pending_suggestions: 0,
            has_desync: false,
            valid: true,
            ambiguous: false,
            inspected: true,
            modified_ms: mod_ms,
        });
        scan_dir(root, &path, depth + 1, entries, inspected_docs);
    }

    for (name, path) in files {
        if entries.len() >= MAX_SCAN_ENTRIES {
            break;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let mod_ms = fs::metadata(&path).ok().and_then(|m| modified_ms(&m));
        let mut open_discussions = 0usize;
        let mut pending_suggestions = 0usize;
        let mut has_desync = false;
        let mut valid = true;
        let mut ambiguous = false;
        let inspected = *inspected_docs < MAX_INSPECTED_DOCS;

        if inspected {
            *inspected_docs += 1;
            match TeffService::open_document(&path) {
                Ok(view) => {
                    valid = view.valid;
                    has_desync = view.has_stale;
                    ambiguous = view.ambiguous;
                    for discussion in &view.discussions {
                        if discussion.thread_status != "resolved" {
                            open_discussions += 1;
                        }
                        for proposal in &discussion.proposals {
                            if proposal.verdict == "pending" && !proposal.superseded {
                                pending_suggestions += 1;
                            }
                        }
                    }
                }
                Err(_) => {
                    valid = false;
                }
            }
        }

        entries.push(WorkspaceFileEntry {
            path: normalize_path_string(&path),
            relative_path: normalize_path_string(rel),
            name,
            is_dir: false,
            open_discussions,
            pending_suggestions,
            has_desync,
            valid,
            ambiguous,
            inspected,
            modified_ms: mod_ms,
        });
    }
}

pub fn create_document_impl(
    path: &str,
    initial_content: Option<String>,
) -> Result<DocumentView, CommandError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(CommandError::new("invalid_path", "Document path is empty."));
    }
    let path_buf = PathBuf::from(trimmed);
    validate_no_parent_traversal(&path_buf)?;
    if !is_markdown_file(&path_buf) {
        return Err(CommandError::new(
            "invalid_path",
            "New documents must use a .md or .markdown extension.",
        ));
    }
    if let Some(parent) = path_buf.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| {
            CommandError::new("io_error", format!("Cannot create parent directory: {err}"))
        })?;
    }
    let content = initial_content.unwrap_or_else(|| {
        let stem = path_buf
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("Untitled");
        let title = stem.replace(['-', '_'], " ");
        format!("# {title}\n\n")
    });

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path_buf)
        .map_err(|err| {
            CommandError::new(
                "io_error",
                format!("Cannot create document '{}': {err}", path_buf.display()),
            )
        })?;
    file.write_all(content.as_bytes()).map_err(|err| {
        CommandError::new("io_error", format!("Cannot write new document: {err}"))
    })?;
    file.sync_all()
        .map_err(|err| CommandError::new("io_error", format!("Cannot sync new document: {err}")))?;
    Ok(TeffService::open_document(&path_buf)?)
}

pub fn create_directory_impl(path: &str) -> Result<String, CommandError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(CommandError::new(
            "invalid_path",
            "Directory path is empty.",
        ));
    }
    let path_buf = PathBuf::from(trimmed);
    validate_no_parent_traversal(&path_buf)?;
    fs::create_dir_all(&path_buf).map_err(|err| {
        CommandError::new(
            "io_error",
            format!("Cannot create directory '{}': {err}", path_buf.display()),
        )
    })?;
    let canonical = fs::canonicalize(&path_buf).unwrap_or(path_buf);
    Ok(normalize_path_string(&canonical))
}

pub fn rename_document_impl(from: &str, to: &str) -> Result<String, CommandError> {
    let from_path = PathBuf::from(from.trim());
    let to_path = PathBuf::from(to.trim());
    validate_no_parent_traversal(&from_path)?;
    validate_no_parent_traversal(&to_path)?;
    if !from_path.exists() {
        return Err(CommandError::new(
            "io_error",
            format!("Source path does not exist: {}", from_path.display()),
        ));
    }
    if !is_markdown_file(&to_path) {
        return Err(CommandError::new(
            "invalid_path",
            "Renamed documents must use a .md or .markdown extension.",
        ));
    }
    if to_path.exists() {
        return Err(CommandError::new(
            "io_error",
            format!("Destination already exists: {}", to_path.display()),
        ));
    }
    if let Some(parent) = to_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| {
            CommandError::new("io_error", format!("Cannot create target directory: {err}"))
        })?;
    }
    fs::rename(&from_path, &to_path).map_err(|err| {
        CommandError::new(
            "io_error",
            format!("Cannot rename '{}': {err}", from_path.display()),
        )
    })?;
    Ok(normalize_path_string(&to_path))
}

fn read_git_config(cwd: Option<&Path>, key: &str) -> Option<String> {
    let mut cmd = Command::new("git");
    if let Some(dir) = cwd {
        if dir.is_dir() {
            cmd.current_dir(dir);
        } else if let Some(parent) = dir.parent()
            && parent.is_dir()
        {
            cmd.current_dir(parent);
        }
    }
    let output = cmd.args(["config", "--get", key]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    if value.is_empty() { None } else { Some(value) }
}

pub fn git_user_identity_impl(path: Option<&str>) -> GitIdentityView {
    let cwd = path
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(Path::new);
    GitIdentityView {
        name: read_git_config(cwd, "user.name"),
        email: read_git_config(cwd, "user.email"),
    }
}

pub fn git_remotes_impl(repo_path: &str) -> Result<Vec<String>, CommandError> {
    let git = teff_git::Git::open(repo_path).map_err(ServiceError::from)?;
    let output = Command::new("git")
        .current_dir(git.root())
        .arg("remote")
        .output()
        .map_err(|err| {
            CommandError::new("git_error", format!("Failed to run git remote: {err}"))
        })?;
    if !output.status.success() {
        return Err(CommandError::new(
            "git_error",
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    let remotes = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    Ok(remotes)
}

pub fn git_recent_commits_impl(
    repo_path: &str,
    relative_path: Option<&str>,
    limit: Option<usize>,
) -> Result<Vec<GitCommitSummary>, CommandError> {
    let git = teff_git::Git::open(repo_path).map_err(ServiceError::from)?;
    let max_count = limit.unwrap_or(20).clamp(1, 100);
    let mut cmd = Command::new("git");
    cmd.current_dir(git.root()).args([
        "log",
        &format!("-n{max_count}"),
        "--format=%H%x00%h%x00%an%x00%ar%x00%s",
    ]);
    if let Some(rel) = relative_path
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        validate_no_parent_traversal(Path::new(rel))?;
        cmd.args(["--", rel]);
    }
    let output = cmd
        .output()
        .map_err(|err| CommandError::new("git_error", format!("Failed to run git log: {err}")))?;
    if !output.status.success() {
        // An unborn repository has no commits yet; return empty list cleanly.
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("does not have any commits yet") || stderr.contains("unknown revision") {
            return Ok(Vec::new());
        }
        return Err(CommandError::new("git_error", stderr.trim().to_owned()));
    }
    let mut commits = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let parts: Vec<&str> = line.split('\0').collect();
        if parts.len() >= 5 {
            commits.push(GitCommitSummary {
                sha: parts[0].to_owned(),
                short_sha: parts[1].to_owned(),
                author: parts[2].to_owned(),
                relative_date: parts[3].to_owned(),
                subject: parts[4..].join(" "),
            });
        }
    }
    Ok(commits)
}

pub fn document_fingerprint_impl(path: &str) -> Result<DocumentFingerprint, CommandError> {
    let path_buf = PathBuf::from(path.trim());
    let metadata = fs::metadata(&path_buf).map_err(|err| {
        CommandError::new(
            "io_error",
            format!("Cannot stat '{}': {err}", path_buf.display()),
        )
    })?;
    let bytes = fs::read(&path_buf).map_err(|err| {
        CommandError::new(
            "io_error",
            format!("Cannot read '{}': {err}", path_buf.display()),
        )
    })?;
    Ok(DocumentFingerprint {
        path: normalize_path_string(&path_buf),
        content_token: ContentToken::from_bytes(&bytes).as_str().to_owned(),
        modified_ms: modified_ms(&metadata),
        size: metadata.len(),
    })
}
