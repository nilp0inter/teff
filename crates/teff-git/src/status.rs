use std::path::{Path, PathBuf};

use crate::util::{git_bytes_to_path, git_bytes_to_string};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoStatus {
    pub head: HeadState,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub entries: Vec<StatusEntry>,
}

impl RepoStatus {
    pub fn is_clean(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn is_on_main(&self) -> bool {
        matches!(
            &self.head,
            HeadState::Branch { name, .. } if name == "main"
        )
    }

    pub fn conflict_paths(&self) -> Vec<&Path> {
        self.entries
            .iter()
            .filter(|entry| entry.is_conflict())
            .map(|entry| entry.path.as_path())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadState {
    Branch {
        name: String,
        commit: Option<String>,
    },
    Detached {
        commit: String,
    },
}

impl HeadState {
    pub fn branch_name(&self) -> Option<&str> {
        match self {
            Self::Branch { name, .. } => Some(name),
            Self::Detached { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    pub path: PathBuf,
    pub original_path: Option<PathBuf>,
    pub index_status: Option<char>,
    pub worktree_status: Option<char>,
    pub kind: StatusKind,
}

impl StatusEntry {
    pub fn is_conflict(&self) -> bool {
        self.kind == StatusKind::Unmerged
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Ordinary,
    RenameOrCopy,
    Unmerged,
    Untracked,
    Ignored,
}

pub(crate) fn parse_status(output: &[u8]) -> Result<RepoStatus, String> {
    let mut oid: Option<String> = None;
    let mut head: Option<String> = None;
    let mut upstream: Option<String> = None;
    let mut ahead: Option<u32> = None;
    let mut behind: Option<u32> = None;
    let mut entries = Vec::new();

    let mut records = output.split(|byte| *byte == 0);
    while let Some(record) = records.next() {
        if record.is_empty() {
            continue;
        }
        if let Some(rest) = record.strip_prefix(b"# ") {
            let header = git_bytes_to_string(rest);
            if let Some(value) = header.strip_prefix("branch.oid ") {
                oid = Some(value.to_owned());
            } else if let Some(value) = header.strip_prefix("branch.head ") {
                head = Some(value.to_owned());
            } else if let Some(value) = header.strip_prefix("branch.upstream ") {
                upstream = Some(value.to_owned());
            } else if let Some(value) = header.strip_prefix("branch.ab ") {
                let mut counts = value.split_whitespace();
                let ahead_text = counts
                    .next()
                    .ok_or_else(|| "missing ahead count in branch.ab".to_owned())?;
                let behind_text = counts
                    .next()
                    .ok_or_else(|| "missing behind count in branch.ab".to_owned())?;
                ahead = Some(
                    ahead_text
                        .strip_prefix('+')
                        .ok_or_else(|| format!("malformed ahead count {ahead_text}"))?
                        .parse::<u32>()
                        .map_err(|_| format!("malformed ahead count {ahead_text}"))?,
                );
                behind = Some(
                    behind_text
                        .strip_prefix('-')
                        .ok_or_else(|| format!("malformed behind count {behind_text}"))?
                        .parse::<u32>()
                        .map_err(|_| format!("malformed behind count {behind_text}"))?,
                );
            }
            continue;
        }

        let entry = match record[0] {
            b'1' => {
                let parts: Vec<&[u8]> = record.splitn(9, |byte| *byte == b' ').collect();
                if parts.len() != 9 || parts[0] != b"1" {
                    return Err(format!("malformed ordinary status record: {:?}", record));
                }
                let (index_status, worktree_status) = parse_xy(parts[1])?;
                StatusEntry {
                    path: parse_status_path(parts[8])?,
                    original_path: None,
                    index_status: Some(index_status),
                    worktree_status: Some(worktree_status),
                    kind: StatusKind::Ordinary,
                }
            }
            b'2' => {
                let parts: Vec<&[u8]> = record.splitn(10, |byte| *byte == b' ').collect();
                if parts.len() != 10 || parts[0] != b"2" {
                    return Err(format!("malformed rename status record: {:?}", record));
                }
                let (index_status, worktree_status) = parse_xy(parts[1])?;
                let original = records
                    .next()
                    .ok_or_else(|| "missing original path for rename status".to_owned())?;
                StatusEntry {
                    path: parse_status_path(parts[9])?,
                    original_path: Some(parse_status_path(original)?),
                    index_status: Some(index_status),
                    worktree_status: Some(worktree_status),
                    kind: StatusKind::RenameOrCopy,
                }
            }
            b'u' => {
                let parts: Vec<&[u8]> = record.splitn(11, |byte| *byte == b' ').collect();
                if parts.len() != 11 || parts[0] != b"u" {
                    return Err(format!("malformed unmerged status record: {:?}", record));
                }
                let (index_status, worktree_status) = parse_xy(parts[1])?;
                StatusEntry {
                    path: parse_status_path(parts[10])?,
                    original_path: None,
                    index_status: Some(index_status),
                    worktree_status: Some(worktree_status),
                    kind: StatusKind::Unmerged,
                }
            }
            b'?' => {
                let path = record
                    .strip_prefix(b"? ")
                    .ok_or_else(|| format!("malformed untracked status record: {:?}", record))?;
                StatusEntry {
                    path: parse_status_path(path)?,
                    original_path: None,
                    index_status: None,
                    worktree_status: None,
                    kind: StatusKind::Untracked,
                }
            }
            b'!' => {
                let path = record
                    .strip_prefix(b"! ")
                    .ok_or_else(|| format!("malformed ignored status record: {:?}", record))?;
                StatusEntry {
                    path: parse_status_path(path)?,
                    original_path: None,
                    index_status: None,
                    worktree_status: None,
                    kind: StatusKind::Ignored,
                }
            }
            _ => {
                return Err(format!(
                    "unexpected porcelain v2 record: {}",
                    String::from_utf8_lossy(record)
                ));
            }
        };
        entries.push(entry);
    }

    let head_name = head.ok_or_else(|| "missing # branch.head header".to_owned())?;
    let oid = oid.ok_or_else(|| "missing # branch.oid header".to_owned())?;
    let commit = if oid == "(initial)" { None } else { Some(oid) };
    let head = if head_name == "(detached)" {
        HeadState::Detached {
            commit: commit.ok_or_else(|| "detached HEAD without a commit".to_owned())?,
        }
    } else {
        HeadState::Branch {
            name: head_name,
            commit,
        }
    };

    Ok(RepoStatus {
        head,
        upstream,
        ahead,
        behind,
        entries,
    })
}

fn parse_status_path(bytes: &[u8]) -> Result<PathBuf, String> {
    if bytes.is_empty() {
        return Err("empty path in status output".to_owned());
    }
    git_bytes_to_path(bytes)
}

fn parse_xy(token: &[u8]) -> Result<(char, char), String> {
    if token.len() != 2 || !token[0].is_ascii() || !token[1].is_ascii() {
        return Err(format!("malformed XY status field: {:?}", token));
    }
    Ok((token[0] as char, token[1] as char))
}
