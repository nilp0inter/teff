use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ORIGIN, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::AppState;
use crate::config::Config;
use crate::cookies::{
    AuthCookiePayload, COOKIE_VERSION, CookieKind, OAUTH_LIFETIME_SECS, OAuthCookiePayload,
    SESSION_LIFETIME_SECS, clear_cookie_header, constant_time_eq, random_token_base64url,
    read_auth_cookie, read_oauth_cookie, seal_value, set_cookie_header,
};
use crate::error::ApiError;

pub const MAX_AUTH_BODY_BYTES: usize = 4 * 1024;
pub const CLIENT_HEADER: &str = "x-teff-client";
pub const CSRF_HEADER: &str = "x-csrf-token";
pub const EXPECTED_USER_HEADER: &str = "x-teff-expected-user";
pub const REFRESH_WINDOW_SECS: i64 = 120;

#[derive(Serialize)]
pub struct BootstrapResponse {
    pub mode: &'static str,
    pub instance_id: String,
    pub version: &'static str,
    pub github_install_url: String,
    pub engine_url: String,
    pub engine_revision: String,
    pub allow_direct_commits: bool,
}

#[derive(Serialize)]
pub struct SessionUser {
    pub id: String,
    pub node_id: String,
    pub login: String,
    pub actor: String,
}

#[derive(Serialize)]
pub struct SessionResponse {
    pub user: Option<SessionUser>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub csrf_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_expires_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_expires_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_expires_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_required: Option<bool>,
}

#[derive(Serialize)]
pub struct StartAuthResponse {
    pub authorize_url: String,
}

#[derive(Deserialize)]
pub struct CompleteAuthRequest {
    pub code: String,
    pub state: String,
}

#[derive(Deserialize)]
pub struct DisconnectRequest {
    pub confirm_all_devices: bool,
}

#[derive(Deserialize)]
struct GitHubTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
    refresh_token_expires_in: Option<i64>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct GitHubUserResponse {
    id: u64,
    node_id: String,
    login: String,
}

fn no_store_json<T: Serialize>(value: &T) -> Response {
    let mut response = (StatusCode::OK, Json(value)).into_response();
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn session_response_for(auth: &AuthCookiePayload, now: i64) -> SessionResponse {
    let refresh_required = auth.access_expires_at <= now + REFRESH_WINDOW_SECS;
    SessionResponse {
        user: Some(SessionUser {
            actor: format!("github:{}", auth.user_id),
            id: auth.user_id.clone(),
            node_id: auth.user_node_id.clone(),
            login: auth.login.clone(),
        }),
        csrf_token: Some(auth.csrf_token.clone()),
        access_expires_at: Some(auth.access_expires_at),
        refresh_expires_at: Some(auth.refresh_expires_at),
        session_expires_at: Some(auth.session_expires_at),
        refresh_required: Some(refresh_required),
    }
}

pub fn require_exact_origin(headers: &HeaderMap, config: &Config) -> Result<(), ApiError> {
    let origin = headers
        .get(ORIGIN)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::access_denied("missing Origin header"))?;
    if origin != config.public_url {
        return Err(ApiError::access_denied("Origin does not match instance"));
    }
    Ok(())
}

pub fn require_client_header(headers: &HeaderMap) -> Result<(), ApiError> {
    let val = headers
        .get(CLIENT_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if val != "browser" {
        return Err(ApiError::access_denied(
            "missing or invalid X-Teff-Client header",
        ));
    }
    Ok(())
}

pub fn require_protected_session(
    headers: &HeaderMap,
    config: &Config,
    require_fresh_access: bool,
) -> Result<AuthCookiePayload, ApiError> {
    require_exact_origin(headers, config)?;
    let auth = read_auth_cookie(headers, config)
        .ok_or_else(|| ApiError::auth_required("authentication required"))?;
    let now = config.clock.now_secs();
    if auth.session_expires_at <= now {
        return Err(ApiError::auth_required("session expired"));
    }
    let expected_user = headers
        .get(EXPECTED_USER_HEADER)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::invalid_input("missing X-Teff-Expected-User header"))?;
    if !constant_time_eq(expected_user, &auth.user_id) {
        return Err(ApiError::session_changed(
            "active browser session belongs to a different user",
        ));
    }
    let csrf = headers
        .get(CSRF_HEADER)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::access_denied("missing X-CSRF-Token header"))?;
    if !constant_time_eq(csrf, &auth.csrf_token) {
        return Err(ApiError::access_denied("invalid CSRF token"));
    }
    if require_fresh_access && auth.access_expires_at <= now {
        return Err(ApiError::auth_required(
            "access token expired; refresh required",
        ));
    }
    Ok(auth)
}

pub async fn read_json_limited<T: serde::de::DeserializeOwned>(
    body: Body,
    limit: usize,
) -> Result<T, ApiError> {
    let bytes = axum::body::to_bytes(body, limit)
        .await
        .map_err(|_| ApiError::payload_too_large(format!("request body exceeds {limit} bytes")))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::invalid_input("malformed JSON request body"))
}

pub async fn bootstrap(State(state): State<AppState>) -> Response {
    no_store_json(&BootstrapResponse {
        mode: "hosted",
        instance_id: state.config.instance_id.clone(),
        version: env!("CARGO_PKG_VERSION"),
        github_install_url: state.config.github_install_url.clone(),
        engine_url: state.config.engine_manifest.engine_url.clone(),
        engine_revision: state.config.engine_manifest.engine_revision.clone(),
        allow_direct_commits: state.config.allow_direct_commits,
    })
}

pub async fn session(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let now = state.config.clock.now_secs();
    match read_auth_cookie(&headers, &state.config) {
        Some(auth) if auth.session_expires_at > now && auth.refresh_expires_at > now => {
            no_store_json(&session_response_for(&auth, now))
        }
        _ => no_store_json(&SessionResponse {
            user: None,
            csrf_token: None,
            access_expires_at: None,
            refresh_expires_at: None,
            session_expires_at: None,
            refresh_required: None,
        }),
    }
}

pub async fn start_auth(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    require_exact_origin(&headers, &state.config)?;
    require_client_header(&headers)?;
    // Reject oversized bodies even if start takes no fields.
    let raw = axum::body::to_bytes(body, MAX_AUTH_BODY_BYTES)
        .await
        .map_err(|_| ApiError::payload_too_large("request body exceeds 4096 bytes"))?;
    if !raw.is_empty() {
        let value: serde_json::Value = serde_json::from_slice(&raw)
            .map_err(|_| ApiError::invalid_input("malformed JSON request body"))?;
        if value.is_object()
            && value
                .as_object()
                .is_some_and(|m| m.contains_key("return_to"))
        {
            return Err(ApiError::invalid_input("return_to is not accepted"));
        }
    }

    let oauth_state = random_token_base64url(32)?;
    let pkce_verifier = random_token_base64url(32)?;
    let pkce_challenge = pkce_s256(&pkce_verifier);
    let now = state.config.clock.now_secs();
    let payload = OAuthCookiePayload {
        v: COOKIE_VERSION,
        state: oauth_state.clone(),
        pkce_verifier,
        expires_at: now + OAUTH_LIFETIME_SECS,
    };
    let sealed = seal_value(&state.config, CookieKind::OAuth, &payload)?;
    let cookie_hdr = set_cookie_header(
        &state.config,
        CookieKind::OAuth,
        sealed,
        OAUTH_LIFETIME_SECS,
    )?;

    let mut authorize_url = reqwest::Url::parse(&format!(
        "{}/login/oauth/authorize",
        state.config.github_web_origin
    ))
    .map_err(|_| ApiError::github_unavailable("invalid GitHub authorize URL"))?;
    authorize_url
        .query_pairs_mut()
        .append_pair("client_id", &state.config.github_client_id)
        .append_pair("redirect_uri", &state.config.callback_url())
        .append_pair("state", &oauth_state)
        .append_pair("code_challenge", &pkce_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("scope", "offline_access")
        .append_pair("prompt", "select_account");

    let mut response = no_store_json(&StartAuthResponse {
        authorize_url: authorize_url.to_string(),
    });
    response.headers_mut().append(SET_COOKIE, cookie_hdr);
    Ok(response)
}

pub async fn complete_auth(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    require_exact_origin(&headers, &state.config)?;
    require_client_header(&headers)?;
    let req: CompleteAuthRequest = read_json_limited(body, MAX_AUTH_BODY_BYTES).await?;
    if req.code.trim().is_empty() || req.state.trim().is_empty() {
        return Err(ApiError::invalid_input("code and state are required"));
    }

    let now = state.config.clock.now_secs();
    let oauth = read_oauth_cookie(&headers, &state.config)
        .ok_or_else(|| ApiError::auth_required("missing or invalid OAuth state cookie"))?;
    if oauth.expires_at <= now {
        return Err(ApiError::auth_required(
            "OAuth state expired; restart sign-in",
        ));
    }
    // On state mismatch, do NOT clear the newer OAuth cookie.
    if !constant_time_eq(&oauth.state, &req.state) {
        return Err(ApiError::auth_required("OAuth state mismatch"));
    }

    let token_url = format!(
        "{}/login/oauth/access_token",
        state.config.github_web_origin
    );
    let callback_url = state.config.callback_url();
    let form = [
        ("client_id", state.config.github_client_id.as_str()),
        ("client_secret", state.config.github_client_secret.as_str()),
        ("code", req.code.trim()),
        ("redirect_uri", callback_url.as_str()),
        ("code_verifier", oauth.pkce_verifier.as_str()),
    ];
    let token_resp: GitHubTokenResponse = state.github.post_oauth_form(&token_url, &form).await?;
    if token_resp.error.is_some() {
        return Err(ApiError::auth_required(
            "GitHub authorization code rejected",
        ));
    }
    let access_token = token_resp
        .access_token
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::github_unavailable("GitHub did not return an access token"))?;
    let refresh_token = token_resp.refresh_token.unwrap_or_default();
    let access_expires_at = now + token_resp.expires_in.unwrap_or(8 * 60 * 60).max(0);
    let refresh_expires_at = now
        + token_resp
            .refresh_token_expires_in
            .unwrap_or(SESSION_LIFETIME_SECS)
            .max(0);
    let session_expires_at = now + SESSION_LIFETIME_SECS;

    let user: GitHubUserResponse = state.github.get_authenticated_user(&access_token).await?;
    if user.node_id.is_empty() || user.login.is_empty() {
        return Err(ApiError::github_unavailable(
            "GitHub returned incomplete user profile",
        ));
    }

    let csrf_token = random_token_base64url(32)?;
    let auth_payload = AuthCookiePayload {
        v: COOKIE_VERSION,
        user_id: user.id.to_string(),
        user_node_id: user.node_id,
        login: user.login,
        access_token,
        refresh_token,
        access_expires_at,
        refresh_expires_at,
        session_expires_at,
        csrf_token,
    };
    let sealed = seal_value(&state.config, CookieKind::Auth, &auth_payload)?;
    let auth_cookie = set_cookie_header(
        &state.config,
        CookieKind::Auth,
        sealed,
        SESSION_LIFETIME_SECS,
    )?;
    let clear_oauth = clear_cookie_header(&state.config, CookieKind::OAuth);

    let mut response = no_store_json(&session_response_for(&auth_payload, now));
    response.headers_mut().append(SET_COOKIE, auth_cookie);
    response.headers_mut().append(SET_COOKIE, clear_oauth);
    Ok(response)
}

pub async fn refresh_auth(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let raw = axum::body::to_bytes(body, MAX_AUTH_BODY_BYTES)
        .await
        .map_err(|_| ApiError::payload_too_large("request body exceeds 4096 bytes"))?;
    let _ = raw;
    let auth = require_protected_session(&headers, &state.config, false)?;
    let now = state.config.clock.now_secs();
    if auth.refresh_token.is_empty() || auth.refresh_expires_at <= now {
        return Err(ApiError::auth_required(
            "refresh token expired; sign in again",
        ));
    }

    let token_url = format!(
        "{}/login/oauth/access_token",
        state.config.github_web_origin
    );
    let form = [
        ("client_id", state.config.github_client_id.as_str()),
        ("client_secret", state.config.github_client_secret.as_str()),
        ("grant_type", "refresh_token"),
        ("refresh_token", auth.refresh_token.as_str()),
    ];
    let token_resp: GitHubTokenResponse =
        match state.github.post_oauth_form(&token_url, &form).await {
            Ok(resp) => resp,
            Err(_) => {
                return Err(ApiError::auth_required(
                    "token refresh failed; sign in again",
                ));
            }
        };
    if token_resp.error.is_some() {
        return Err(ApiError::auth_required(
            "refresh token rejected; sign in again",
        ));
    }
    let access_token = token_resp
        .access_token
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::auth_required("refresh response missing access token"))?;
    let refresh_token = token_resp
        .refresh_token
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| auth.refresh_token.clone());
    let access_expires_at =
        (now + token_resp.expires_in.unwrap_or(8 * 60 * 60).max(0)).min(auth.session_expires_at);
    let refresh_expires_at = (now
        + token_resp
            .refresh_token_expires_in
            .unwrap_or(auth.refresh_expires_at - now)
            .max(0))
    .min(auth.session_expires_at);

    // Preserve user identity, CSRF token, and absolute session expiry.
    let updated = AuthCookiePayload {
        v: COOKIE_VERSION,
        user_id: auth.user_id,
        user_node_id: auth.user_node_id,
        login: auth.login,
        access_token,
        refresh_token,
        access_expires_at,
        refresh_expires_at,
        session_expires_at: auth.session_expires_at,
        csrf_token: auth.csrf_token,
    };
    let remaining_ttl = (updated.session_expires_at - now).max(0);
    let sealed = seal_value(&state.config, CookieKind::Auth, &updated)?;
    let auth_cookie = set_cookie_header(&state.config, CookieKind::Auth, sealed, remaining_ttl)?;

    let mut response = no_store_json(&session_response_for(&updated, now));
    response.headers_mut().append(SET_COOKIE, auth_cookie);
    Ok(response)
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    require_exact_origin(&headers, &state.config)?;
    require_client_header(&headers)?;
    let _ = axum::body::to_bytes(body, MAX_AUTH_BODY_BYTES)
        .await
        .map_err(|_| ApiError::payload_too_large("request body exceeds 4096 bytes"))?;

    // If a valid unexpired session exists, enforce CSRF and expected-user guards,
    // and best-effort revoke the current access token on GitHub.
    let now = state.config.clock.now_secs();
    let mut access_token_revoked = false;
    if let Some(auth) = read_auth_cookie(&headers, &state.config)
        && auth.session_expires_at > now
    {
        let expected_user = headers
            .get(EXPECTED_USER_HEADER)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| ApiError::invalid_input("missing X-Teff-Expected-User header"))?;
        if !constant_time_eq(expected_user, &auth.user_id) {
            return Err(ApiError::session_changed(
                "active browser session belongs to a different user",
            ));
        }
        let csrf = headers
            .get(CSRF_HEADER)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| ApiError::access_denied("missing X-CSRF-Token header"))?;
        if !constant_time_eq(csrf, &auth.csrf_token) {
            return Err(ApiError::access_denied("invalid CSRF token"));
        }
        access_token_revoked = state
            .github
            .revoke_token(
                &state.config.github_client_id,
                &state.config.github_client_secret,
                &auth.access_token,
            )
            .await;
    }

    let mut response = no_store_json(&serde_json::json!({
        "signed_out": true,
        "github_revoked": false,
        "access_token_revoked": access_token_revoked
    }));
    response.headers_mut().append(
        SET_COOKIE,
        clear_cookie_header(&state.config, CookieKind::Auth),
    );
    response.headers_mut().append(
        SET_COOKIE,
        clear_cookie_header(&state.config, CookieKind::OAuth),
    );
    Ok(response)
}

pub async fn disconnect(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let auth = require_protected_session(&headers, &state.config, true)?;
    let req: DisconnectRequest = read_json_limited(body, MAX_AUTH_BODY_BYTES).await?;
    if !req.confirm_all_devices {
        return Err(ApiError::invalid_input(
            "explicit confirmation of all-device revocation is required",
        ));
    }

    let ok = state
        .github
        .revoke_grant(
            &state.config.github_client_id,
            &state.config.github_client_secret,
            &auth.access_token,
        )
        .await;
    if !ok {
        // Retain cookies for retry.
        return Err(ApiError::revocation_unconfirmed());
    }

    let mut response = no_store_json(&serde_json::json!({
        "disconnected": true,
        "github_revoked": true
    }));
    response.headers_mut().append(
        SET_COOKIE,
        clear_cookie_header(&state.config, CookieKind::Auth),
    );
    response.headers_mut().append(
        SET_COOKIE,
        clear_cookie_header(&state.config, CookieKind::OAuth),
    );
    Ok(response)
}

pub fn pkce_s256(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub fn json_ok_bytes(bytes: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
