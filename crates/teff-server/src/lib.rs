pub mod assets;
pub mod auth;
pub mod config;
pub mod cookies;
pub mod error;
pub mod github;

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, HeaderName, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderValue, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};

use crate::assets::CSP_HEADER;
use crate::config::Config;
use crate::github::GitHubClient;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub github: GitHubClient,
}

impl AppState {
    pub fn new(config: Config) -> Result<Self, String> {
        let github = GitHubClient::new(
            config.github_api_origin.clone(),
            config.max_upstream_requests,
        )?;
        Ok(Self {
            config: Arc::new(config),
            github,
        })
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/bootstrap", get(auth::bootstrap))
        .route("/api/session", get(auth::session))
        .route("/api/auth/start", post(auth::start_auth))
        .route("/auth/github/callback", get(assets::serve_callback_page))
        .route("/api/auth/complete", post(auth::complete_auth))
        .route("/api/auth/refresh", post(auth::refresh_auth))
        .route("/api/logout", post(auth::logout))
        .route("/api/disconnect", post(auth::disconnect))
        .route("/api/github", post(github::proxy))
        .fallback(assets::serve_fallback)
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

async fn healthz() -> Response {
    let mut response =
        (StatusCode::OK, Json(serde_json::json!({ "status": "ok" }))).into_response();
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn security_headers(request: Request<Body>, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(CSP_HEADER),
    );
    response
}
