//! Structured tool errors and result conversion.

use rmcp::model::CallToolResult;
use serde::Serialize;
use serde_json::{Map, Value, json};
use teff_service::ServiceError;

/// A caller-visible tool failure encoded in `structuredContent`.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolError {
    pub code: String,
    pub message: String,
    pub details: Option<Value>,
}

impl ToolError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: None,
        }
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new("invalid_input", message)
    }

    pub fn from_service(error: ServiceError) -> Self {
        let details = match &error {
            ServiceError::StaleContentToken { expected, actual } => {
                Some(json!({ "expected": expected, "actual": actual }))
            }
            ServiceError::StaleHead {
                operation,
                expected,
                actual,
            } => Some(json!({
                "operation": operation,
                "expected": expected,
                "actual": actual
            })),
            ServiceError::StaleRemoteHead { expected, actual } => {
                Some(json!({ "expected": expected, "actual": actual }))
            }
            ServiceError::StaleDocument {
                path,
                expected,
                actual,
            } => Some(json!({
                "path": path,
                "expected": expected.as_str(),
                "actual": actual.as_str()
            })),
            ServiceError::DirtyWorktree { entries } => Some(json!({ "entries": entries })),
            ServiceError::UnresolvedConflicts { paths } => Some(json!({ "paths": paths })),
            ServiceError::RecoveryTargetNotFound { discussion_id } => {
                Some(json!({ "discussion_id": discussion_id }))
            }
            ServiceError::Locked { path } => Some(json!({ "path": path.display().to_string() })),
            _ => None,
        };
        Self {
            code: error.code().to_owned(),
            message: error.to_string(),
            details,
        }
    }

    /// Encode this error as an MCP tool-level error result.
    pub fn into_result(self) -> CallToolResult {
        let mut error = Map::new();
        error.insert("code".to_owned(), Value::String(self.code));
        error.insert("message".to_owned(), Value::String(self.message));
        if let Some(details) = self.details {
            error.insert("details".to_owned(), details);
        }
        let mut envelope = Map::new();
        envelope.insert("error".to_owned(), Value::Object(error));
        CallToolResult::structured_error(Value::Object(envelope))
    }
}

impl From<ServiceError> for ToolError {
    fn from(error: ServiceError) -> Self {
        Self::from_service(error)
    }
}

/// Convert a service result into a structured MCP tool result.
pub fn finish<T>(result: Result<T, ToolError>) -> CallToolResult
where
    T: Serialize,
{
    match result {
        Ok(value) => match serde_json::to_value(value) {
            Ok(value) => CallToolResult::structured(value),
            Err(error) => ToolError::new("serialization_error", error.to_string()).into_result(),
        },
        Err(error) => error.into_result(),
    }
}
