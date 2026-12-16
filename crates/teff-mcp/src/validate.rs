//! Strict adapter-level validation for MCP tool inputs.

use std::path::{Component, Path, PathBuf};

use teff_service::ContentToken;
use uuid::{Uuid, Variant};

use crate::error::ToolError;

pub(crate) fn validate_actor(actor: &str) -> Result<(), ToolError> {
    if actor.trim().is_empty() {
        return Err(ToolError::invalid_input(
            "actor must be a non-empty caller-supplied attribution label",
        ));
    }
    Ok(())
}

/// Parse a content token that must be exactly 40 lowercase hexadecimal characters.
pub(crate) fn parse_content_token(field: &str, value: &str) -> Result<ContentToken, ToolError> {
    let valid = value.len() == 40
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !valid {
        return Err(ToolError::invalid_input(format!(
            "{field} must be a 40-character lowercase hexadecimal SHA-1 content token"
        )));
    }
    Ok(ContentToken(value.to_owned()))
}

/// Require a full lowercase hexadecimal Git commit SHA.
pub(crate) fn validate_commit_sha(field: &str, value: &str) -> Result<(), ToolError> {
    validate_hex_exact(field, value, 40)
}

fn validate_hex_exact(field: &str, value: &str, length: usize) -> Result<(), ToolError> {
    let valid = value.len() == length
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !valid {
        return Err(ToolError::invalid_input(format!(
            "{field} must be exactly {length} lowercase hexadecimal characters"
        )));
    }
    Ok(())
}

/// Require a canonical lowercase hyphenated UUIDv7 with the RFC 4122 variant.
pub(crate) fn validate_uuid(field: &str, value: &str) -> Result<(), ToolError> {
    if value.len() != 36 {
        return Err(invalid_uuid(field));
    }
    let parsed = Uuid::parse_str(value).map_err(|_| invalid_uuid(field))?;
    if parsed.hyphenated().to_string() != value
        || parsed.get_version_num() != 7
        || parsed.get_variant() != Variant::RFC4122
    {
        return Err(invalid_uuid(field));
    }
    Ok(())
}

fn invalid_uuid(field: &str) -> ToolError {
    ToolError::invalid_input(format!(
        "{field} must be a canonical lowercase hyphenated UUIDv7"
    ))
}

/// Require a normalized absolute path without traversal or current-directory components.
pub(crate) fn absolute_path(field: &str, value: &str) -> Result<PathBuf, ToolError> {
    if value.is_empty() {
        return Err(ToolError::invalid_input(format!(
            "{field} must not be empty"
        )));
    }
    if value.contains('\0') {
        return Err(ToolError::invalid_input(format!(
            "{field} must not contain NUL bytes"
        )));
    }
    let path = Path::new(value);
    if !path.is_absolute() {
        return Err(ToolError::invalid_input(format!(
            "{field} must be an absolute path"
        )));
    }
    if path
        .components()
        .any(|component| matches!(component, Component::CurDir | Component::ParentDir))
    {
        return Err(ToolError::invalid_input(format!(
            "{field} must not contain '.' or '..' components"
        )));
    }
    Ok(path.to_path_buf())
}

/// Require a normalized repository-relative path containing only normal components.
pub(crate) fn repo_relative_path(field: &str, value: &str) -> Result<PathBuf, ToolError> {
    if value.is_empty() {
        return Err(ToolError::invalid_input(format!(
            "{field} must not be empty"
        )));
    }
    if value.contains('\0') {
        return Err(ToolError::invalid_input(format!(
            "{field} must not contain NUL bytes"
        )));
    }
    if value.ends_with('/') {
        return Err(ToolError::invalid_input(format!(
            "{field} must name a file, not a directory"
        )));
    }
    let path = Path::new(value);
    if path.is_absolute() {
        return Err(ToolError::invalid_input(format!(
            "{field} must be a repository-relative path"
        )));
    }
    let mut has_normal = false;
    for component in path.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            _ => {
                return Err(ToolError::invalid_input(format!(
                    "{field} must be a normalized repository-relative path"
                )));
            }
        }
    }
    if !has_normal {
        return Err(ToolError::invalid_input(format!(
            "{field} must not be empty"
        )));
    }
    Ok(path.to_path_buf())
}
