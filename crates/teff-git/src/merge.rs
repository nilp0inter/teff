use std::path::PathBuf;

use crate::error::CommandDiagnostics;
use crate::util::{git_bytes_to_path, git_bytes_to_string};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictStage {
    pub stage: u8,
    pub mode: String,
    pub object: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictEntry {
    pub path: PathBuf,
    pub stages: Vec<ConflictStage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    UpToDate {
        commit: String,
        diagnostics: CommandDiagnostics,
    },
    FastForward {
        previous: Option<String>,
        commit: String,
        diagnostics: CommandDiagnostics,
    },
    Merged {
        previous: Option<String>,
        commit: String,
        diagnostics: CommandDiagnostics,
    },
    Conflicts {
        conflicts: Vec<ConflictEntry>,
        diagnostics: CommandDiagnostics,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreparedMerge {
    UpToDate {
        commit: String,
        diagnostics: CommandDiagnostics,
    },
    FastForward {
        previous: Option<String>,
        commit: String,
        diagnostics: CommandDiagnostics,
    },
    Prepared {
        ours: String,
        theirs: String,
        base: String,
        diagnostics: CommandDiagnostics,
    },
    Conflicts {
        ours: String,
        theirs: String,
        base: String,
        conflicts: Vec<ConflictEntry>,
        diagnostics: CommandDiagnostics,
    },
}

impl PreparedMerge {
    pub fn diagnostics(&self) -> &CommandDiagnostics {
        match self {
            Self::UpToDate { diagnostics, .. }
            | Self::FastForward { diagnostics, .. }
            | Self::Prepared { diagnostics, .. }
            | Self::Conflicts { diagnostics, .. } => diagnostics,
        }
    }

    pub fn has_conflicts(&self) -> bool {
        matches!(self, Self::Conflicts { .. })
    }

    pub fn is_prepared(&self) -> bool {
        matches!(self, Self::Prepared { .. } | Self::Conflicts { .. })
    }

    pub fn commit(&self) -> Option<&str> {
        match self {
            Self::UpToDate { commit, .. } | Self::FastForward { commit, .. } => Some(commit),
            Self::Prepared { .. } | Self::Conflicts { .. } => None,
        }
    }
}

impl MergeOutcome {
    pub fn diagnostics(&self) -> &CommandDiagnostics {
        match self {
            Self::UpToDate { diagnostics, .. }
            | Self::FastForward { diagnostics, .. }
            | Self::Merged { diagnostics, .. }
            | Self::Conflicts { diagnostics, .. } => diagnostics,
        }
    }

    pub fn has_conflicts(&self) -> bool {
        matches!(self, Self::Conflicts { .. })
    }

    pub fn commit(&self) -> Option<&str> {
        match self {
            Self::UpToDate { commit, .. }
            | Self::FastForward { commit, .. }
            | Self::Merged { commit, .. } => Some(commit),
            Self::Conflicts { .. } => None,
        }
    }
}

pub(crate) fn parse_conflicts(output: &[u8]) -> Result<Vec<ConflictEntry>, String> {
    let mut entries: Vec<ConflictEntry> = Vec::new();
    for record in output.split(|byte| *byte == 0) {
        if record.is_empty() {
            continue;
        }
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(|| format!("malformed unmerged entry: {:?}", record))?;
        let (meta, path) = record.split_at(tab);
        let path = &path[1..];
        let mut fields = meta.split(|byte| *byte == b' ');
        let mode = fields
            .next()
            .ok_or_else(|| "missing conflict mode".to_owned())?;
        let object = fields
            .next()
            .ok_or_else(|| "missing conflict object".to_owned())?;
        let stage = fields
            .next()
            .ok_or_else(|| "missing conflict stage".to_owned())?;
        if fields.next().is_some() {
            return Err(format!("extra fields in unmerged entry: {:?}", record));
        }
        let stage = std::str::from_utf8(stage)
            .map_err(|_| "conflict stage is not UTF-8".to_owned())?
            .parse::<u8>()
            .map_err(|_| "conflict stage is not a number".to_owned())?;
        if !(1..=3).contains(&stage) {
            return Err(format!("invalid conflict stage {stage}"));
        }
        let path = git_bytes_to_path(path)?;
        let stage_entry = ConflictStage {
            stage,
            mode: git_bytes_to_string(mode),
            object: git_bytes_to_string(object),
        };
        if let Some(last) = entries.last_mut() {
            if last.path == path {
                last.stages.push(stage_entry);
                continue;
            }
        }
        entries.push(ConflictEntry {
            path,
            stages: vec![stage_entry],
        });
    }
    for entry in &mut entries {
        entry.stages.sort_by_key(|stage| stage.stage);
    }
    Ok(entries)
}
