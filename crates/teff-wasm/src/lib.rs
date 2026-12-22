//! Browser engine bindings for the Teff document service.
//!
//! Every function performs one engine operation on exact raw bytes supplied by
//! the caller and returns exact result bytes where the operation produces
//! bytes. Whole documents travel as `Uint8Array`, never JSON number arrays.
//! Errors reject with `{ code, message }` objects carrying the same codes the
//! native service exposes.

use serde::Serialize;
use wasm_bindgen::{JsError, JsValue, prelude::*};

use teff_service::{
    AddCommentRequest, AddSuggestionRequest, ApplyAcceptedRequest, ByteDocument, ContentToken,
    DecideRequest, DirectEditRequest, DocumentOperation, ReattachRequest, RecoveryRequest,
    ReopenRequest, ReplyRequest, ResolveRequest, ReviewRequest, SemanticConflictPlan, ServiceError,
    SuggestRequest,
};

fn to_bindgen_error(error: serde_wasm_bindgen::Error) -> JsError {
    JsError::new(&format!("engine serialization error: {error}"))
}

fn to_js_value<T: Serialize>(value: &T) -> Result<JsValue, serde_wasm_bindgen::Error> {
    // Match serde_json's wire contract: Option::None -> null and maps -> plain
    // objects, while keeping serialize_bytes_as_arrays = false so whole
    // documents remain Uint8Array.
    let serializer = serde_wasm_bindgen::Serializer::new()
        .serialize_missing_as_null(true)
        .serialize_maps_as_objects(true);
    value.serialize(&serializer)
}

fn to_js_error(error: ServiceError) -> JsError {
    let body = serde_json::json!({
        "code": error.code(),
        "message": error.to_string(),
    });
    match to_js_value(&body) {
        Ok(value) => wasm_bindgen::throw_val(value),
        Err(_) => JsError::new(&format!("engine error: {error}")),
    }
}

fn parse_request<T: serde::de::DeserializeOwned>(kind: &str, value: JsValue) -> Result<T, JsError> {
    serde_wasm_bindgen::from_value(value)
        .map_err(|error| JsError::new(&format!("invalid {kind} request: {error}")))
}

#[derive(Serialize)]
struct MutationWire {
    bytes: serde_bytes::ByteBuf,
    preview: bool,
    view: teff_service::DocumentView,
}

#[derive(Serialize)]
struct RecoveryWire {
    bytes: serde_bytes::ByteBuf,
    view: teff_service::DocumentView,
    receipt: teff_service::RecoveryReceipt,
}

#[derive(Serialize)]
struct MergeViewWire {
    path: String,
    status: String,
    merged: Option<serde_bytes::ByteBuf>,
    conflict_report: Option<teff_service::DocumentConflictReportView>,
}

fn mutation_wire(document: ByteDocument, preview: bool, path: &str) -> JsValue {
    let view = document.view(path);
    let wire = MutationWire {
        bytes: serde_bytes::ByteBuf::from(document.into_bytes()),
        preview,
        view,
    };
    to_js_value(&wire).expect("mutation wire is serializable")
}

/// Inspect raw bytes. Returns the standard document view only; the input bytes
/// are not copied back.
#[wasm_bindgen]
pub fn document_view(path: &str, raw: &[u8]) -> Result<JsValue, JsError> {
    let document = ByteDocument::from_bytes(raw.to_vec()).map_err(to_js_error)?;
    to_js_value(&document.view(path)).map_err(to_bindgen_error)
}

/// Readable-document check over raw bytes.
#[wasm_bindgen]
pub fn check(path: &str, raw: &[u8], strict: bool) -> Result<JsValue, JsError> {
    let document = ByteDocument::from_bytes(raw.to_vec()).map_err(to_js_error)?;
    to_js_value(&document.check(path, strict)).map_err(to_bindgen_error)
}

/// Publication validity check: exact token plus commit-permitted content.
/// Resolves `true` on success; rejects with the service error code otherwise.
#[wasm_bindgen]
pub fn validate_for_commit(path: &str, raw: &[u8], expected_token: &str) -> Result<bool, JsError> {
    let document = ByteDocument::from_bytes(raw.to_vec()).map_err(to_js_error)?;
    document
        .validate_for_commit(path, &ContentToken(expected_token.to_owned()))
        .map_err(to_js_error)?;
    Ok(true)
}

/// Prepares one document operation. `kind` selects the operation and the
/// request payload uses the same snake_case serde shapes as the native API.
/// Returns `{ bytes, preview, view }` with exact result bytes.
#[wasm_bindgen]
pub fn prepare(
    path: &str,
    raw: &[u8],
    expected_token: &str,
    kind: &str,
    request: JsValue,
) -> Result<JsValue, JsError> {
    let document = ByteDocument::from_bytes(raw.to_vec()).map_err(to_js_error)?;
    let expected = ContentToken(expected_token.to_owned());
    let mutation = match kind {
        "add_comment" => {
            let request: AddCommentRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::AddComment(&request))
        }
        "reply" => {
            let request: ReplyRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::Reply(&request))
        }
        "reopen" => {
            let request: ReopenRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::Reopen(&request))
        }
        "resolve" => {
            let request: ResolveRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::Resolve(&request))
        }
        "suggest" => {
            let request: SuggestRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::Suggest(&request))
        }
        "add_suggestion" => {
            let request: AddSuggestionRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::AddSuggestion(&request))
        }
        "reattach" => {
            let request: ReattachRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::Reattach(&request))
        }
        "decide" => {
            let request: DecideRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::Decide(&request))
        }
        "apply_accepted" => {
            let request: ApplyAcceptedRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::ApplyAccepted(&request))
        }
        "direct_edit" => {
            let request: DirectEditRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::DirectEdit(&request))
        }
        "desktop_direct_edit" => {
            let request: DirectEditRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::DesktopDirectEdit(&request))
        }
        "review" => {
            let request: ReviewRequest = parse_request(kind, request)?;
            document.prepare(&expected, DocumentOperation::Review(&request))
        }
        other => {
            return Err(JsError::new(&format!("unknown operation kind `{other}`")));
        }
    }
    .map_err(to_js_error)?;
    Ok(mutation_wire(mutation.document, mutation.preview, path))
}

/// Prepares recovery. `restore` supplies the pinned commit bytes exactly for
/// `restore_from_commit` and must be `undefined` for every other mode.
/// Returns `{ bytes, view, receipt }`.
#[wasm_bindgen]
pub fn recover(
    path: &str,
    raw: &[u8],
    expected_token: &str,
    request: JsValue,
    restore: JsValue,
) -> Result<JsValue, JsError> {
    let document = ByteDocument::from_bytes(raw.to_vec()).map_err(to_js_error)?;
    let request: RecoveryRequest = parse_request("recovery", request)?;
    let restore_bytes: Option<serde_bytes::ByteBuf> = if restore.is_undefined() || restore.is_null()
    {
        None
    } else {
        Some(
            serde_wasm_bindgen::from_value(restore)
                .map_err(|error| JsError::new(&format!("invalid restore bytes: {error}")))?,
        )
    };
    let recovery = document
        .recover(
            &ContentToken(expected_token.to_owned()),
            &request,
            restore_bytes.map(|bytes| bytes.into_vec()),
        )
        .map_err(to_js_error)?;
    let view = recovery.document.view(path);
    let wire = RecoveryWire {
        bytes: serde_bytes::ByteBuf::from(recovery.document.into_bytes()),
        view,
        receipt: recovery.receipt,
    };
    to_js_value(&wire).map_err(to_bindgen_error)
}

/// Three-way semantic merge of whole documents. Returns the per-document view
/// with `merged` as `Uint8Array` when clean.
#[wasm_bindgen]
pub fn semantic_merge(
    path: &str,
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
) -> Result<JsValue, JsError> {
    let view = ByteDocument::semantic_merge(path, base, ours, theirs).map_err(to_js_error)?;
    let wire = MergeViewWire {
        path: view.path,
        status: view.status,
        merged: view.merged.map(serde_bytes::ByteBuf::from),
        conflict_report: view.conflict_report,
    };
    to_js_value(&wire).map_err(to_bindgen_error)
}

/// Applies an explicit conflict plan and returns the resolved raw bytes.
#[wasm_bindgen]
pub fn resolve_semantic_conflicts(
    path: &str,
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    plan: JsValue,
) -> Result<JsValue, JsError> {
    let plan: SemanticConflictPlan = parse_request("conflict plan", plan)?;
    let document = ByteDocument::resolve_semantic_conflicts(path, base, ours, theirs, &plan)
        .map_err(to_js_error)?;
    let bytes = serde_bytes::ByteBuf::from(document.into_bytes());
    to_js_value(&bytes).map_err(to_bindgen_error)
}

/// Engine crate version for diagnostics.
#[wasm_bindgen]
pub fn engine_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}
