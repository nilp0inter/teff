use std::path::{Component, Path, PathBuf};

use axum::body::Body;
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

use crate::AppState;
use crate::error::ApiError;

pub const CSP_HEADER: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'; img-src 'self' blob: data:; style-src 'self' 'unsafe-inline'; font-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

pub async fn serve_callback_page(State(state): State<AppState>) -> Response {
    serve_index(&state.config.assets_dir).await
}

pub async fn serve_fallback(State(state): State<AppState>, uri: Uri) -> Response {
    let path = uri.path();
    // Never serve index.html for unknown API, auth, or engine routes.
    if path.starts_with("/api/")
        || path == "/api"
        || path.starts_with("/auth/")
        || path == "/auth"
        || path.starts_with("/engine/")
    {
        if path.starts_with("/engine/") {
            return serve_static_only(&state.config.assets_dir, path).await;
        }
        return ApiError::not_found("route not found").into_response();
    }

    if path == "/" || path == "/index.html" {
        return serve_index(&state.config.assets_dir).await;
    }

    // Try exact static file first.
    if let Some(rel) = safe_relative_path(path) {
        let candidate = state.config.assets_dir.join(&rel);
        if is_safe_regular_file(&state.config.assets_dir, &candidate) {
            return send_file(&candidate, cache_policy_for(path)).await;
        }
        // Missing path with a file extension must return 404, not index.html.
        if rel.extension().is_some() {
            return ApiError::not_found("asset not found").into_response();
        }
    } else {
        return ApiError::invalid_input("invalid asset path").into_response();
    }

    // Unknown SPA navigation without extension gets 404 so only known app
    // entrypoints serve index.html.
    ApiError::not_found("route not found").into_response()
}

async fn serve_static_only(root: &Path, path: &str) -> Response {
    let Some(rel) = safe_relative_path(path) else {
        return ApiError::invalid_input("invalid asset path").into_response();
    };
    let candidate = root.join(&rel);
    if !is_safe_regular_file(root, &candidate) {
        return ApiError::not_found("asset not found").into_response();
    }
    send_file(&candidate, cache_policy_for(path)).await
}

async fn serve_index(root: &Path) -> Response {
    let index = root.join("index.html");
    send_file(&index, "no-store").await
}

fn cache_policy_for(path: &str) -> &'static str {
    if path.starts_with("/assets/") || path.starts_with("/engine/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-store"
    }
}

fn safe_relative_path(path: &str) -> Option<PathBuf> {
    let stripped = path.strip_prefix('/')?;
    if stripped.is_empty() || stripped.contains('\\') || stripped.bytes().any(|b| b < 0x20) {
        return None;
    }
    let mut out = PathBuf::new();
    for component in Path::new(stripped).components() {
        match component {
            Component::Normal(part) => out.push(part),
            _ => return None,
        }
    }
    Some(out)
}

fn is_safe_regular_file(root: &Path, candidate: &Path) -> bool {
    let Ok(canonical_root) = root.canonicalize() else {
        return false;
    };
    let Ok(canonical_candidate) = candidate.canonicalize() else {
        return false;
    };
    canonical_candidate.starts_with(&canonical_root) && canonical_candidate.is_file()
}

async fn send_file(path: &Path, cache_control: &'static str) -> Response {
    let owned = path.to_path_buf();
    let result = tokio::task::spawn_blocking(move || std::fs::read(owned)).await;
    match result {
        Ok(Ok(bytes)) => {
            let mut response = Response::new(Body::from(bytes));
            *response.status_mut() = StatusCode::OK;
            response.headers_mut().insert(
                CONTENT_TYPE,
                HeaderValue::from_static(content_type_for(path)),
            );
            response
                .headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static(cache_control));
            response
        }
        _ => ApiError::not_found("asset not found").into_response(),
    }
}

pub fn content_type_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
