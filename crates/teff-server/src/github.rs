use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::header::{ACCEPT, AUTHORIZATION, CACHE_CONTROL, RETRY_AFTER, USER_AGENT};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use reqwest::Client;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::sync::Semaphore;

use teff_service::{ByteDocument, ContentToken};

use crate::AppState;
use crate::auth::{read_json_limited, require_protected_session};
use crate::error::ApiError;

pub const GITHUB_API_VERSION: &str = "2026-03-10";
pub const MAX_PROXY_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_MARKDOWN_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_COMMIT_PATHS: usize = 100;
pub const MAX_COMMIT_ADDITION_BYTES: usize = 10 * 1024 * 1024;
pub const UPSTREAM_TIMEOUT_SECS: u64 = 10;

#[derive(Clone)]
pub struct GitHubClient {
    http: Client,
    api_origin: String,
    semaphore: Arc<Semaphore>,
}

impl GitHubClient {
    pub fn new(api_origin: String, max_concurrent: usize) -> Result<Self, String> {
        let http = Client::builder()
            .timeout(Duration::from_secs(UPSTREAM_TIMEOUT_SECS))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("teff-server/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| "failed to construct HTTP client".to_owned())?;
        Ok(Self {
            http,
            api_origin: api_origin.trim_end_matches('/').to_owned(),
            semaphore: Arc::new(Semaphore::new(max_concurrent.max(1))),
        })
    }

    fn acquire(&self) -> Result<tokio::sync::OwnedSemaphorePermit, ApiError> {
        self.semaphore
            .clone()
            .try_acquire_owned()
            .map_err(|_| ApiError::server_busy())
    }

    async fn read_bounded(response: reqwest::Response, limit: usize) -> Result<Vec<u8>, ApiError> {
        if let Some(len) = response.content_length()
            && len > limit as u64
        {
            return Err(ApiError::payload_too_large(
                "upstream response exceeds size limit",
            ));
        }
        let mut resp = response;
        let mut buf = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|_| ApiError::github_unavailable("upstream connection interrupted"))?
        {
            if buf.len() + chunk.len() > limit {
                return Err(ApiError::payload_too_large(
                    "upstream response exceeds size limit",
                ));
            }
            buf.extend_from_slice(&chunk);
        }
        Ok(buf)
    }

    fn map_status(status: StatusCode, headers: &reqwest::header::HeaderMap) -> ApiError {
        let retry_after = headers
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|secs| *secs <= 86_400);
        match status {
            StatusCode::UNAUTHORIZED => ApiError::auth_required("GitHub rejected credentials"),
            StatusCode::FORBIDDEN => {
                if headers
                    .get("x-ratelimit-remaining")
                    .and_then(|v| v.to_str().ok())
                    == Some("0")
                {
                    ApiError::github_rate_limited(retry_after)
                } else {
                    ApiError::access_denied("GitHub denied access")
                }
            }
            StatusCode::TOO_MANY_REQUESTS => ApiError::github_rate_limited(retry_after),
            StatusCode::NOT_FOUND => ApiError::not_found("GitHub resource not found"),
            StatusCode::CONFLICT | StatusCode::UNPROCESSABLE_ENTITY => {
                ApiError::conflict("GitHub rejected the request")
            }
            s if s.is_redirection() => {
                ApiError::github_unavailable("GitHub returned an unexpected redirect")
            }
            _ => ApiError::github_unavailable("GitHub upstream error"),
        }
    }

    pub async fn post_oauth_form<T: DeserializeOwned>(
        &self,
        url: &str,
        form: &[(&str, &str)],
    ) -> Result<T, ApiError> {
        let _permit = self.acquire()?;
        let response = self
            .http
            .post(url)
            .header(ACCEPT, "application/json")
            .form(form)
            .send()
            .await
            .map_err(|_| ApiError::github_unavailable("GitHub auth endpoint unreachable"))?;
        let status = response.status();
        let headers = response.headers().clone();
        if !status.is_success() {
            return Err(Self::map_status(status, &headers));
        }
        let bytes = Self::read_bounded(response, 64 * 1024).await?;
        serde_json::from_slice(&bytes)
            .map_err(|_| ApiError::github_unavailable("malformed GitHub auth response"))
    }

    pub async fn get_authenticated_user<T: DeserializeOwned>(
        &self,
        access_token: &str,
    ) -> Result<T, ApiError> {
        self.rest_get(access_token, "/user", &[]).await
    }

    pub async fn revoke_grant(
        &self,
        client_id: &str,
        client_secret: &str,
        access_token: &str,
    ) -> bool {
        self.revoke_oauth_resource("grant", client_id, client_secret, access_token)
            .await
    }

    pub async fn revoke_token(
        &self,
        client_id: &str,
        client_secret: &str,
        access_token: &str,
    ) -> bool {
        self.revoke_oauth_resource("token", client_id, client_secret, access_token)
            .await
    }

    async fn revoke_oauth_resource(
        &self,
        resource: &str,
        client_id: &str,
        client_secret: &str,
        access_token: &str,
    ) -> bool {
        let Ok(_permit) = self.acquire() else {
            return false;
        };
        let url = format!("{}/applications/{client_id}/{resource}", self.api_origin);
        let result = self
            .http
            .delete(url)
            .basic_auth(client_id, Some(client_secret))
            .header(ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
            .json(&serde_json::json!({ "access_token": access_token }))
            .send()
            .await;
        match result {
            Ok(resp) => resp.status() == StatusCode::NO_CONTENT || resp.status() == StatusCode::OK,
            Err(_) => false,
        }
    }

    async fn rest_get<T: DeserializeOwned>(
        &self,
        token: &str,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, ApiError> {
        let _permit = self.acquire()?;
        let url = format!("{}{path}", self.api_origin);
        let mut req = self
            .http
            .get(url)
            .header(ACCEPT, "application/vnd.github+json")
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
            .header(
                USER_AGENT,
                concat!("teff-server/", env!("CARGO_PKG_VERSION")),
            );
        if !query.is_empty() {
            req = req.query(query);
        }
        let response = req
            .send()
            .await
            .map_err(|_| ApiError::github_unavailable("GitHub API unreachable"))?;
        let status = response.status();
        let headers = response.headers().clone();
        if !status.is_success() {
            return Err(Self::map_status(status, &headers));
        }
        let bytes = Self::read_bounded(response, MAX_PROXY_BYTES).await?;
        serde_json::from_slice(&bytes)
            .map_err(|_| ApiError::github_unavailable("malformed GitHub API response"))
    }

    async fn rest_get_bytes(
        &self,
        token: &str,
        path: &str,
        limit: usize,
    ) -> Result<Vec<u8>, ApiError> {
        let _permit = self.acquire()?;
        let url = format!("{}{path}", self.api_origin);
        let response = self
            .http
            .get(url)
            .header(ACCEPT, "application/vnd.github.raw+json")
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
            .send()
            .await
            .map_err(|_| ApiError::github_unavailable("GitHub API unreachable"))?;
        let status = response.status();
        let headers = response.headers().clone();
        if !status.is_success() {
            return Err(Self::map_status(status, &headers));
        }
        Self::read_bounded(response, limit).await
    }

    async fn graphql(
        &self,
        token: &str,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<serde_json::Value, ApiError> {
        let _permit = self.acquire()?;
        let url = format!("{}/graphql", self.api_origin);
        let response = self
            .http
            .post(url)
            .header(ACCEPT, "application/vnd.github+json")
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
            .json(&serde_json::json!({
                "query": query,
                "variables": variables,
            }))
            .send()
            .await
            .map_err(|_| ApiError::github_unavailable("GitHub GraphQL unreachable"))?;
        let status = response.status();
        let headers = response.headers().clone();
        if !status.is_success() {
            return Err(Self::map_status(status, &headers));
        }
        let bytes = Self::read_bounded(response, MAX_PROXY_BYTES).await?;
        let body: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|_| ApiError::github_unavailable("malformed GitHub GraphQL response"))?;
        if let Some(errors) = body.get("errors").and_then(|v| v.as_array())
            && !errors.is_empty()
        {
            let first_type = errors[0].get("type").and_then(|v| v.as_str()).unwrap_or("");
            let first_msg = errors[0]
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("GitHub GraphQL error");
            if first_type == "FORBIDDEN" {
                return Err(ApiError::access_denied(
                    "GitHub denied the GraphQL operation",
                ));
            }
            if first_type == "NOT_FOUND" {
                return Err(ApiError::not_found("GitHub resource not found"));
            }
            if first_msg.to_ascii_lowercase().contains("expectedheadoid")
                || first_msg.to_ascii_lowercase().contains("head")
                    && first_msg.to_ascii_lowercase().contains("match")
            {
                return Err(ApiError::stale_head("remote branch head changed"));
            }
            if first_msg.to_ascii_lowercase().contains("already exists") {
                return Err(ApiError::conflict("GitHub resource already exists"));
            }
            return Err(ApiError::github_unavailable(
                "GitHub GraphQL operation failed",
            ));
        }
        body.get("data")
            .cloned()
            .ok_or_else(|| ApiError::github_unavailable("GitHub GraphQL response missing data"))
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GitHubOperation {
    Installations {
        page: Option<u32>,
        per_page: Option<u32>,
    },
    Repositories {
        installation_id: u64,
        page: Option<u32>,
        per_page: Option<u32>,
    },
    Repository {
        repository_id: Option<String>,
        owner: Option<String>,
        name: Option<String>,
    },
    Branches {
        repository_id: String,
        page: Option<u32>,
        per_page: Option<u32>,
    },
    Tree {
        repository_id: String,
        commit_oid: String,
        #[serde(default)]
        path: String,
    },
    Document {
        repository_id: String,
        commit_oid: String,
        path: String,
    },
    Asset {
        repository_id: String,
        commit_oid: String,
        path: String,
    },
    History {
        repository_id: String,
        ref_name: String,
        path: Option<String>,
        limit: Option<u32>,
        cursor: Option<String>,
    },
    Ref {
        repository_id: String,
        ref_name: String,
    },
    Compare {
        repository_id: String,
        base_oid: String,
        head_oid: String,
    },
    Commit {
        repository_id: String,
        commit_oid: String,
        #[serde(default)]
        include_tree: bool,
    },
    PullRequests {
        repository_id: String,
        head_ref: Option<String>,
        base_ref: Option<String>,
        state: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    },
    CreateRef {
        repository_id: String,
        expected_parent_oid: String,
        publication_id: String,
    },
    CreateCommit {
        repository_id: String,
        ref_id: String,
        expected_head_oid: String,
        headline: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        additions: Vec<CommitAdditionInput>,
        #[serde(default)]
        deletions: Vec<CommitDeletionInput>,
    },
    CreatePullRequest {
        repository_id: String,
        base_ref_name: String,
        head_ref_name: String,
        title: String,
        #[serde(default)]
        body: String,
    },
}

#[derive(Debug, Deserialize)]
pub struct CommitAdditionInput {
    pub path: String,
    pub contents_base64: String,
}

#[derive(Debug, Deserialize)]
pub struct CommitDeletionInput {
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
struct RepoMeta {
    repository_id: String,
    owner: String,
    name: String,
    full_name: String,
    default_branch: Option<String>,
    is_empty: bool,
    archived: bool,
    disabled: bool,
    viewer_permission: String,
    can_push: bool,
}

#[derive(Debug, Clone, Serialize)]
struct TreeEntry {
    name: String,
    path: String,
    kind: &'static str,
    mode: String,
    oid: String,
    size: Option<u64>,
}

pub async fn proxy(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let auth = require_protected_session(&headers, &state.config, true)?;
    let op: GitHubOperation = read_json_limited(body, MAX_PROXY_BYTES).await?;
    let result = dispatch(
        &state.github,
        &auth.access_token,
        &auth.user_id,
        state.config.allow_direct_commits,
        op,
    )
    .await?;
    let mut response = (StatusCode::OK, Json(result)).into_response();
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

async fn dispatch(
    gh: &GitHubClient,
    token: &str,
    user_id: &str,
    allow_direct_commits: bool,
    op: GitHubOperation,
) -> Result<serde_json::Value, ApiError> {
    match op {
        GitHubOperation::Installations { page, per_page } => {
            let p = page.unwrap_or(1).max(1);
            let pp = per_page.unwrap_or(50).clamp(1, 100);
            let resp: serde_json::Value = gh
                .rest_get(
                    token,
                    "/user/installations",
                    &[("page", p.to_string()), ("per_page", pp.to_string())],
                )
                .await?;
            Ok(resp)
        }
        GitHubOperation::Repositories {
            installation_id,
            page,
            per_page,
        } => {
            let p = page.unwrap_or(1).max(1);
            let pp = per_page.unwrap_or(50).clamp(1, 100);
            let path = format!("/user/installations/{installation_id}/repositories");
            let resp: serde_json::Value = gh
                .rest_get(
                    token,
                    &path,
                    &[("page", p.to_string()), ("per_page", pp.to_string())],
                )
                .await?;
            Ok(resp)
        }
        GitHubOperation::Repository {
            repository_id,
            owner,
            name,
        } => {
            let meta = match (repository_id, owner, name) {
                (Some(id), _, _) => resolve_repo_by_id(gh, token, &id).await?,
                (None, Some(o), Some(n)) => resolve_repo_by_name(gh, token, &o, &n).await?,
                _ => {
                    return Err(ApiError::invalid_input(
                        "repository requires repository_id or owner and name",
                    ));
                }
            };
            Ok(serde_json::to_value(meta).unwrap())
        }
        GitHubOperation::Branches {
            repository_id,
            page,
            per_page,
        } => {
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            let pp = per_page.unwrap_or(50).clamp(1, 100);
            let _ = page;
            let data = gh
                .graphql(
                    token,
                    r#"query($id: ID!, $first: Int!) {
                      node(id: $id) {
                        ... on Repository {
                          refs(refPrefix: "refs/heads/", first: $first) {
                            pageInfo { hasNextPage }
                            nodes {
                              id
                              name
                              target {
                                ... on Commit { oid tree { oid } }
                              }
                            }
                          }
                        }
                      }
                    }"#,
                    serde_json::json!({ "id": meta.repository_id, "first": pp }),
                )
                .await?;
            let refs = data
                .pointer("/node/refs")
                .ok_or_else(|| ApiError::not_found("repository not found"))?;
            let has_next = refs
                .pointer("/pageInfo/hasNextPage")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut branches = Vec::new();
            if let Some(nodes) = refs.get("nodes").and_then(|v| v.as_array()) {
                for node in nodes {
                    let Some(ref_id) = node.get("id").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let Some(name) = node.get("name").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let head_oid = node
                        .pointer("/target/oid")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let tree_oid = node
                        .pointer("/target/tree/oid")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    branches.push(serde_json::json!({
                        "ref_id": ref_id,
                        "name": name,
                        "head_oid": head_oid,
                        "tree_oid": tree_oid,
                    }));
                }
            }
            Ok(serde_json::json!({
                "repository": meta,
                "branches": branches,
                "has_next_page": has_next,
            }))
        }
        GitHubOperation::Tree {
            repository_id,
            commit_oid,
            path,
        } => {
            validate_oid(&commit_oid)?;
            if !path.is_empty() {
                validate_repo_path(&path)?;
            }
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            let tree_oid = resolve_directory_tree_oid(gh, token, &meta, &commit_oid, &path).await?;
            let entries = fetch_tree_nonrecursive(gh, token, &meta, &tree_oid, &path).await?;
            Ok(serde_json::json!({
                "repository_id": meta.repository_id,
                "commit_oid": commit_oid,
                "path": path,
                "tree_oid": tree_oid,
                "entries": entries,
            }))
        }
        GitHubOperation::Document {
            repository_id,
            commit_oid,
            path,
        } => {
            validate_oid(&commit_oid)?;
            validate_markdown_path(&path)?;
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            let entry = resolve_file_entry(gh, token, &meta, &commit_oid, &path).await?;
            if entry.mode != "100644" {
                return Err(ApiError::validation_error(format!(
                    "unsupported file mode {} for {path}; only 100644 is editable",
                    entry.mode
                )));
            }
            let bytes = fetch_blob_bytes(gh, token, &meta, &entry.oid, MAX_MARKDOWN_BYTES).await?;
            Ok(serde_json::json!({
                "repository_id": meta.repository_id,
                "commit_oid": commit_oid,
                "path": path,
                "mode": entry.mode,
                "blob_oid": entry.oid,
                "contents_base64": STANDARD.encode(&bytes),
                "size": bytes.len(),
            }))
        }
        GitHubOperation::Asset {
            repository_id,
            commit_oid,
            path,
        } => {
            validate_oid(&commit_oid)?;
            validate_repo_path(&path)?;
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            let entry = resolve_file_entry(gh, token, &meta, &commit_oid, &path).await?;
            if entry.mode != "100644" {
                return Err(ApiError::validation_error(
                    "asset must be a regular file (100644)",
                ));
            }
            let bytes = fetch_blob_bytes(gh, token, &meta, &entry.oid, MAX_IMAGE_BYTES).await?;
            let mime = detect_allowed_image_mime(&path, &bytes).ok_or_else(|| {
                ApiError::validation_error(
                    "only PNG, JPEG, GIF, WebP, and AVIF images with matching signatures are allowed",
                )
            })?;
            Ok(serde_json::json!({
                "repository_id": meta.repository_id,
                "commit_oid": commit_oid,
                "path": path,
                "blob_oid": entry.oid,
                "mime_type": mime,
                "contents_base64": STANDARD.encode(&bytes),
                "size": bytes.len(),
            }))
        }
        GitHubOperation::History {
            repository_id,
            ref_name,
            path,
            limit,
            cursor,
        } => {
            validate_ref_name(&ref_name)?;
            if let Some(ref p) = path {
                validate_repo_path(p)?;
            }
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            let first = limit.unwrap_or(20).clamp(1, 100);
            let qualified = qualify_head_ref(&ref_name);
            let data = gh
                .graphql(
                    token,
                    r#"query($id: ID!, $ref: String!, $first: Int!, $after: String, $path: String) {
                      node(id: $id) {
                        ... on Repository {
                          ref(qualifiedName: $ref) {
                            target {
                              ... on Commit {
                                history(first: $first, after: $after, path: $path) {
                                  pageInfo { hasNextPage endCursor }
                                  nodes {
                                    oid
                                    message
                                    messageHeadline
                                    messageBody
                                    committedDate
                                    parents(first: 2) { nodes { oid } }
                                    author {
                                      name
                                      user { id login }
                                    }
                                  }
                                }
                              }
                            }
                          }
                        }
                      }
                    }"#,
                    serde_json::json!({
                        "id": meta.repository_id,
                        "ref": qualified,
                        "first": first,
                        "after": cursor,
                        "path": path,
                    }),
                )
                .await?;
            let ref_node = data.pointer("/node/ref");
            if ref_node.is_none() || ref_node.is_some_and(|v| v.is_null()) {
                return Err(ApiError::branch_missing("branch no longer exists"));
            }
            let hist = ref_node
                .and_then(|v| v.pointer("/target/history"))
                .cloned()
                .unwrap_or(
                    serde_json::json!({ "nodes": [], "pageInfo": { "hasNextPage": false } }),
                );
            Ok(hist)
        }
        GitHubOperation::Ref {
            repository_id,
            ref_name,
        } => {
            validate_ref_name(&ref_name)?;
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            let qualified = qualify_head_ref(&ref_name);
            let data = gh
                .graphql(
                    token,
                    r#"query($id: ID!, $ref: String!) {
                      node(id: $id) {
                        ... on Repository {
                          ref(qualifiedName: $ref) {
                            id
                            name
                            target { ... on Commit { oid tree { oid } } }
                          }
                        }
                      }
                    }"#,
                    serde_json::json!({ "id": meta.repository_id, "ref": qualified }),
                )
                .await?;
            let node = data.pointer("/node/ref");
            let Some(node) = node.filter(|v| !v.is_null()) else {
                return Err(ApiError::branch_missing("branch not found"));
            };
            Ok(serde_json::json!({
                "repository_id": meta.repository_id,
                "ref_id": node.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                "name": node.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                "head_oid": node.pointer("/target/oid").and_then(|v| v.as_str()).unwrap_or(""),
                "tree_oid": node.pointer("/target/tree/oid").and_then(|v| v.as_str()).unwrap_or(""),
            }))
        }
        GitHubOperation::Compare {
            repository_id,
            base_oid,
            head_oid,
        } => {
            validate_oid(&base_oid)?;
            validate_oid(&head_oid)?;
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            let path = format!(
                "/repos/{}/{}/compare/{}...{}",
                meta.owner, meta.name, base_oid, head_oid
            );
            gh.rest_get(token, &path, &[]).await
        }
        GitHubOperation::Commit {
            repository_id,
            commit_oid,
            include_tree,
        } => {
            validate_oid(&commit_oid)?;
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            let path = format!(
                "/repos/{}/{}/git/commits/{commit_oid}",
                meta.owner, meta.name
            );
            let commit_val: serde_json::Value = gh.rest_get(token, &path, &[]).await?;
            let mut result = commit_val;
            if include_tree
                && let Some(tree_oid) = result.pointer("/tree/sha").and_then(|v| v.as_str())
            {
                let tree_path = format!("/repos/{}/{}/git/trees/{tree_oid}", meta.owner, meta.name);
                let tree_val: serde_json::Value = gh
                    .rest_get(token, &tree_path, &[("recursive", "1".to_owned())])
                    .await?;
                if tree_val
                    .get("truncated")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    return Err(ApiError::tree_limit_exceeded(
                        "commit tree exceeded GitHub listing limit",
                    ));
                }
                if let Some(obj) = result.as_object_mut() {
                    obj.insert(
                        "tree_entries".to_owned(),
                        tree_val
                            .get("tree")
                            .cloned()
                            .unwrap_or(serde_json::json!([])),
                    );
                }
            }
            Ok(result)
        }
        GitHubOperation::PullRequests {
            repository_id,
            head_ref,
            base_ref,
            state,
            page,
            per_page,
        } => {
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            let p = page.unwrap_or(1).max(1);
            let pp = per_page.unwrap_or(50).clamp(1, 100);
            let st = match state.as_deref() {
                Some("open") => "open",
                Some("closed") => "closed",
                _ => "all",
            };
            let mut query = vec![
                ("state", st.to_owned()),
                ("page", p.to_string()),
                ("per_page", pp.to_string()),
            ];
            if let Some(head) = head_ref {
                let qualified_head = if head.contains(':') {
                    head
                } else {
                    format!("{}:{head}", meta.owner)
                };
                query.push(("head", qualified_head));
            }
            if let Some(base) = base_ref {
                query.push(("base", base));
            }
            let path = format!("/repos/{}/{}/pulls", meta.owner, meta.name);
            let pulls: serde_json::Value = gh.rest_get(token, &path, &query).await?;
            Ok(serde_json::json!({
                "repository_id": meta.repository_id,
                "pull_requests": pulls,
            }))
        }
        GitHubOperation::CreateRef {
            repository_id,
            expected_parent_oid,
            publication_id,
        } => {
            validate_oid(&expected_parent_oid)?;
            validate_publication_id(&publication_id)?;
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            ensure_writable(&meta)?;
            let target_ref = format!("refs/heads/teff/{user_id}/{publication_id}");
            let data = gh
                .graphql(
                    token,
                    r#"mutation($repoId: ID!, $name: String!, $oid: GitObjectID!) {
                      createRef(input: { repositoryId: $repoId, name: $name, oid: $oid }) {
                        ref { id name target { ... on Commit { oid } } }
                      }
                    }"#,
                    serde_json::json!({
                        "repoId": meta.repository_id,
                        "name": target_ref,
                        "oid": expected_parent_oid,
                    }),
                )
                .await?;
            let node = data.pointer("/createRef/ref").ok_or_else(|| {
                ApiError::github_unavailable("createRef returned incomplete result")
            })?;
            let ref_id = node
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::github_unavailable("createRef missing ref id"))?;
            Ok(serde_json::json!({
                "repository_id": meta.repository_id,
                "ref_id": ref_id,
                "name": node.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                "head_oid": node.pointer("/target/oid").and_then(|v| v.as_str()).unwrap_or(""),
            }))
        }
        GitHubOperation::CreateCommit {
            repository_id,
            ref_id,
            expected_head_oid,
            headline,
            body,
            additions,
            deletions,
        } => {
            validate_oid(&expected_head_oid)?;
            if headline.is_empty()
                || headline.contains('\n')
                || headline.contains('\r')
                || headline.trim().is_empty()
            {
                return Err(ApiError::invalid_input(
                    "commit headline must be a nonempty single line",
                ));
            }
            if additions.len() + deletions.len() > MAX_COMMIT_PATHS {
                return Err(ApiError::payload_too_large(format!(
                    "commit exceeds {MAX_COMMIT_PATHS} changed paths"
                )));
            }
            if additions.is_empty() && deletions.is_empty() {
                return Err(ApiError::invalid_input(
                    "commit must contain at least one change",
                ));
            }

            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            ensure_writable(&meta)?;
            verify_ref_belongs_to_repo(
                gh,
                token,
                &ref_id,
                &meta.repository_id,
                user_id,
                allow_direct_commits,
            )
            .await?;

            let mut seen = BTreeSet::new();
            let mut total_bytes = 0usize;
            let mut gql_additions = Vec::with_capacity(additions.len());
            for add in &additions {
                validate_markdown_path(&add.path)?;
                if !seen.insert(add.path.clone()) {
                    return Err(ApiError::invalid_input(format!(
                        "duplicate path in commit: {}",
                        add.path
                    )));
                }
                let raw = STANDARD.decode(&add.contents_base64).map_err(|_| {
                    ApiError::invalid_input(format!("invalid base64 contents for {}", add.path))
                })?;
                if raw.len() > MAX_MARKDOWN_BYTES {
                    return Err(ApiError::payload_too_large(format!(
                        "{} exceeds 2 MiB limit",
                        add.path
                    )));
                }
                total_bytes = total_bytes.saturating_add(raw.len());
                if total_bytes > MAX_COMMIT_ADDITION_BYTES {
                    return Err(ApiError::payload_too_large(
                        "commit addition bytes exceed 10 MiB limit",
                    ));
                }
                // Check existing path mode & ancestors at expected_head_oid.
                if let Some(existing) =
                    resolve_optional_file_entry(gh, token, &meta, &expected_head_oid, &add.path)
                        .await?
                    && existing.mode != "100644"
                {
                    return Err(ApiError::validation_error(format!(
                        "cannot modify non-100644 path {}",
                        add.path
                    )));
                }
                // Validate raw Teff document rules independently on the server.
                let doc = ByteDocument::from_bytes(raw.clone())
                    .map_err(|e| ApiError::validation_error(e.to_string()))?;
                let doc_token = ContentToken::from_bytes(&raw);
                doc.validate_for_commit(&add.path, &doc_token)
                    .map_err(|e| ApiError::validation_error(e.to_string()))?;
                gql_additions.push(serde_json::json!({
                    "path": add.path,
                    "contents": add.contents_base64,
                }));
            }

            let mut gql_deletions = Vec::with_capacity(deletions.len());
            for del in &deletions {
                validate_markdown_path(&del.path)?;
                if !seen.insert(del.path.clone()) {
                    return Err(ApiError::invalid_input(format!(
                        "duplicate path in commit: {}",
                        del.path
                    )));
                }
                if let Some(existing) =
                    resolve_optional_file_entry(gh, token, &meta, &expected_head_oid, &del.path)
                        .await?
                    && existing.mode != "100644"
                {
                    return Err(ApiError::validation_error(format!(
                        "cannot delete non-100644 path {}",
                        del.path
                    )));
                }
                gql_deletions.push(serde_json::json!({ "path": del.path }));
            }

            let mut file_changes = serde_json::Map::new();
            if !gql_additions.is_empty() {
                file_changes.insert(
                    "additions".to_owned(),
                    serde_json::Value::Array(gql_additions),
                );
            }
            if !gql_deletions.is_empty() {
                file_changes.insert(
                    "deletions".to_owned(),
                    serde_json::Value::Array(gql_deletions),
                );
            }

            let mut message = serde_json::Map::new();
            message.insert("headline".to_owned(), serde_json::Value::String(headline));
            if !body.is_empty() {
                message.insert("body".to_owned(), serde_json::Value::String(body));
            }

            let data = gh
                .graphql(
                    token,
                    r#"mutation($input: CreateCommitOnBranchInput!) {
                      createCommitOnBranch(input: $input) {
                        commit { oid url }
                      }
                    }"#,
                    serde_json::json!({
                        "input": {
                            "branch": { "id": ref_id },
                            "expectedHeadOid": expected_head_oid,
                            "message": message,
                            "fileChanges": file_changes,
                        }
                    }),
                )
                .await?;
            let commit = data
                .pointer("/createCommitOnBranch/commit")
                .ok_or_else(|| {
                    ApiError::github_unavailable("createCommitOnBranch missing commit")
                })?;
            let oid = commit
                .get("oid")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::github_unavailable("createCommitOnBranch missing oid"))?;
            let url = commit.get("url").and_then(|v| v.as_str()).unwrap_or("");
            Ok(serde_json::json!({
                "repository_id": meta.repository_id,
                "commit_oid": oid,
                "url": url,
            }))
        }
        GitHubOperation::CreatePullRequest {
            repository_id,
            base_ref_name,
            head_ref_name,
            title,
            body,
        } => {
            validate_ref_name(&base_ref_name)?;
            validate_ref_name(&head_ref_name)?;
            let head_short = head_ref_name
                .strip_prefix("refs/heads/")
                .unwrap_or(&head_ref_name);
            let allowed_prefix = format!("teff/{user_id}/");
            if !head_short.starts_with(&allowed_prefix) {
                return Err(ApiError::access_denied(format!(
                    "pull request head branch must be under {allowed_prefix}"
                )));
            }
            if title.trim().is_empty() {
                return Err(ApiError::invalid_input("pull request title is required"));
            }
            let meta = resolve_repo_by_id(gh, token, &repository_id).await?;
            ensure_writable(&meta)?;
            let data = gh
                .graphql(
                    token,
                    r#"mutation($input: CreatePullRequestInput!) {
                      createPullRequest(input: $input) {
                        pullRequest { id number url state }
                      }
                    }"#,
                    serde_json::json!({
                        "input": {
                            "repositoryId": meta.repository_id,
                            "baseRefName": base_ref_name.strip_prefix("refs/heads/").unwrap_or(&base_ref_name),
                            "headRefName": head_ref_name.strip_prefix("refs/heads/").unwrap_or(&head_ref_name),
                            "title": title,
                            "body": body,
                        }
                    }),
                )
                .await?;
            let pr = data
                .pointer("/createPullRequest/pullRequest")
                .ok_or_else(|| {
                    ApiError::github_unavailable("createPullRequest incomplete result")
                })?;
            let pr_id = pr
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::github_unavailable("createPullRequest missing id"))?;
            Ok(serde_json::json!({
                "repository_id": meta.repository_id,
                "pull_request_id": pr_id,
                "number": pr.get("number").and_then(|v| v.as_u64()).unwrap_or(0),
                "url": pr.get("url").and_then(|v| v.as_str()).unwrap_or(""),
                "state": pr.get("state").and_then(|v| v.as_str()).unwrap_or("OPEN"),
            }))
        }
    }
}

async fn resolve_repo_by_id(
    gh: &GitHubClient,
    token: &str,
    repo_id: &str,
) -> Result<RepoMeta, ApiError> {
    if repo_id.trim().is_empty() {
        return Err(ApiError::invalid_input("repository_id is required"));
    }
    let data = gh
        .graphql(
            token,
            r#"query($id: ID!) {
              node(id: $id) {
                ... on Repository {
                  id
                  name
                  nameWithOwner
                  isEmpty
                  isArchived
                  isDisabled
                  viewerPermission
                  owner { login }
                  defaultBranchRef { name }
                }
              }
            }"#,
            serde_json::json!({ "id": repo_id }),
        )
        .await?;
    let node = data
        .get("node")
        .filter(|v| !v.is_null() && v.get("id").is_some())
        .ok_or_else(|| ApiError::not_found("repository not found"))?;
    parse_repo_node(node)
}

async fn resolve_repo_by_name(
    gh: &GitHubClient,
    token: &str,
    owner: &str,
    name: &str,
) -> Result<RepoMeta, ApiError> {
    if owner.is_empty() || name.is_empty() || owner.contains('/') || name.contains('/') {
        return Err(ApiError::invalid_input("invalid repository owner or name"));
    }
    let data = gh
        .graphql(
            token,
            r#"query($owner: String!, $name: String!) {
              repository(owner: $owner, name: $name) {
                id
                name
                nameWithOwner
                isEmpty
                isArchived
                isDisabled
                viewerPermission
                owner { login }
                defaultBranchRef { name }
              }
            }"#,
            serde_json::json!({ "owner": owner, "name": name }),
        )
        .await?;
    let node = data
        .get("repository")
        .filter(|v| !v.is_null())
        .ok_or_else(|| ApiError::not_found("repository not found"))?;
    parse_repo_node(node)
}

fn parse_repo_node(node: &serde_json::Value) -> Result<RepoMeta, ApiError> {
    let repository_id = node
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::github_unavailable("repository missing node id"))?
        .to_owned();
    let owner = node
        .pointer("/owner/login")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let name = node
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let full_name = node
        .get("nameWithOwner")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let default_branch = node
        .pointer("/defaultBranchRef/name")
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let is_empty = node
        .get("isEmpty")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let archived = node
        .get("isArchived")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let disabled = node
        .get("isDisabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let viewer_permission = node
        .get("viewerPermission")
        .and_then(|v| v.as_str())
        .unwrap_or("READ")
        .to_owned();
    let can_push = matches!(viewer_permission.as_str(), "WRITE" | "MAINTAIN" | "ADMIN")
        && !archived
        && !disabled;
    Ok(RepoMeta {
        repository_id,
        owner,
        name,
        full_name,
        default_branch,
        is_empty,
        archived,
        disabled,
        viewer_permission,
        can_push,
    })
}

fn ensure_writable(meta: &RepoMeta) -> Result<(), ApiError> {
    if meta.archived {
        return Err(ApiError::access_denied("repository is archived"));
    }
    if meta.disabled {
        return Err(ApiError::access_denied("repository is disabled"));
    }
    if !meta.can_push {
        return Err(ApiError::access_denied(
            "write permission is required for this repository",
        ));
    }
    Ok(())
}

async fn verify_ref_belongs_to_repo(
    gh: &GitHubClient,
    token: &str,
    ref_id: &str,
    expected_repo_id: &str,
    user_id: &str,
    allow_direct_commits: bool,
) -> Result<(), ApiError> {
    let data = gh
        .graphql(
            token,
            r#"query($id: ID!) {
              node(id: $id) {
                ... on Ref {
                  id
                  prefix
                  name
                  repository { id }
                }
              }
            }"#,
            serde_json::json!({ "id": ref_id }),
        )
        .await?;
    let node = data
        .get("node")
        .filter(|v| !v.is_null() && v.get("id").is_some())
        .ok_or_else(|| ApiError::branch_missing("target branch ref not found"))?;
    let actual_repo = node
        .pointer("/repository/id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if actual_repo != expected_repo_id {
        return Err(ApiError::access_denied(
            "target ref does not belong to the specified repository",
        ));
    }
    let prefix = node.get("prefix").and_then(|v| v.as_str()).unwrap_or("");
    let name = node.get("name").and_then(|v| v.as_str()).unwrap_or("");
    if prefix != "refs/heads/" {
        return Err(ApiError::access_denied("target ref must be a branch"));
    }
    let allowed_prefix = format!("teff/{user_id}/");
    if !allow_direct_commits && !name.starts_with(&allowed_prefix) {
        return Err(ApiError::access_denied(format!(
            "direct commits outside refs/heads/{allowed_prefix} are disabled; publish via pull request instead"
        )));
    }
    Ok(())
}

async fn fetch_tree_nonrecursive(
    gh: &GitHubClient,
    token: &str,
    meta: &RepoMeta,
    tree_oid: &str,
    prefix: &str,
) -> Result<Vec<TreeEntry>, ApiError> {
    let path = format!("/repos/{}/{}/git/trees/{tree_oid}", meta.owner, meta.name);
    let val: serde_json::Value = gh.rest_get(token, &path, &[]).await?;
    if val
        .get("truncated")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Err(ApiError::tree_limit_exceeded(
            "directory listing exceeded GitHub tree limit",
        ));
    }
    let mut entries = Vec::new();
    if let Some(items) = val.get("tree").and_then(|v| v.as_array()) {
        for item in items {
            let name = item.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let mode = item.get("mode").and_then(|v| v.as_str()).unwrap_or("");
            let item_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let oid = item.get("sha").and_then(|v| v.as_str()).unwrap_or("");
            let size = item.get("size").and_then(|v| v.as_u64());
            let full_path = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            let kind = match (item_type, mode) {
                ("tree", _) => "dir",
                (_, "120000") => "symlink",
                ("commit", _) | (_, "160000") => "submodule",
                _ => "file",
            };
            entries.push(TreeEntry {
                name: name.to_owned(),
                path: full_path,
                kind,
                mode: mode.to_owned(),
                oid: oid.to_owned(),
                size,
            });
        }
    }
    Ok(entries)
}

async fn resolve_directory_tree_oid(
    gh: &GitHubClient,
    token: &str,
    meta: &RepoMeta,
    commit_oid: &str,
    dir_path: &str,
) -> Result<String, ApiError> {
    let commit_path = format!(
        "/repos/{}/{}/git/commits/{commit_oid}",
        meta.owner, meta.name
    );
    let commit: serde_json::Value = gh.rest_get(token, &commit_path, &[]).await?;
    let mut current_tree = commit
        .pointer("/tree/sha")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::github_unavailable("commit missing root tree"))?
        .to_owned();
    if dir_path.is_empty() {
        return Ok(current_tree);
    }
    let mut prefix = String::new();
    for segment in dir_path.split('/') {
        let entries = fetch_tree_nonrecursive(gh, token, meta, &current_tree, &prefix).await?;
        let found = entries
            .into_iter()
            .find(|e| e.name == segment)
            .ok_or_else(|| ApiError::not_found("directory not found"))?;
        if found.kind == "symlink" || found.kind == "submodule" {
            return Err(ApiError::validation_error(
                "symlinks and submodules are not supported",
            ));
        }
        if found.kind != "dir" {
            return Err(ApiError::invalid_input("ancestor path is not a directory"));
        }
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(segment);
        current_tree = found.oid;
    }
    Ok(current_tree)
}

async fn resolve_file_entry(
    gh: &GitHubClient,
    token: &str,
    meta: &RepoMeta,
    commit_oid: &str,
    file_path: &str,
) -> Result<TreeEntry, ApiError> {
    resolve_optional_file_entry(gh, token, meta, commit_oid, file_path)
        .await?
        .ok_or_else(|| ApiError::not_found("file not found"))
}

async fn resolve_optional_file_entry(
    gh: &GitHubClient,
    token: &str,
    meta: &RepoMeta,
    commit_oid: &str,
    file_path: &str,
) -> Result<Option<TreeEntry>, ApiError> {
    let commit_path = format!(
        "/repos/{}/{}/git/commits/{commit_oid}",
        meta.owner, meta.name
    );
    let commit: serde_json::Value = gh.rest_get(token, &commit_path, &[]).await?;
    let mut current_tree = commit
        .pointer("/tree/sha")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::github_unavailable("commit missing root tree"))?
        .to_owned();
    let segments: Vec<&str> = file_path.split('/').collect();
    let Some((last, ancestors)) = segments.split_last() else {
        return Err(ApiError::invalid_input("empty file path"));
    };
    let mut prefix = String::new();
    for segment in ancestors {
        let entries = fetch_tree_nonrecursive(gh, token, meta, &current_tree, &prefix).await?;
        let Some(found) = entries.into_iter().find(|e| e.name == *segment) else {
            return Ok(None);
        };
        if found.kind == "symlink" || found.kind == "submodule" {
            return Err(ApiError::validation_error(
                "symlinks and submodules are not supported",
            ));
        }
        if found.kind != "dir" {
            return Err(ApiError::invalid_input("ancestor path is not a directory"));
        }
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(segment);
        current_tree = found.oid;
    }
    let entries = fetch_tree_nonrecursive(gh, token, meta, &current_tree, &prefix).await?;
    let Some(entry) = entries.into_iter().find(|e| e.name == *last) else {
        return Ok(None);
    };
    if entry.kind == "symlink" || entry.kind == "submodule" {
        return Err(ApiError::validation_error(
            "symlinks and submodules are not supported",
        ));
    }
    if entry.kind != "file" {
        return Err(ApiError::invalid_input("target path is not a regular file"));
    }
    Ok(Some(entry))
}

async fn fetch_blob_bytes(
    gh: &GitHubClient,
    token: &str,
    meta: &RepoMeta,
    blob_oid: &str,
    limit: usize,
) -> Result<Vec<u8>, ApiError> {
    let path = format!("/repos/{}/{}/git/blobs/{blob_oid}", meta.owner, meta.name);
    gh.rest_get_bytes(token, &path, limit).await
}

pub fn validate_repo_path(path: &str) -> Result<(), ApiError> {
    if path.is_empty() {
        return Err(ApiError::invalid_input("path must not be empty"));
    }
    if path.starts_with('/') || path.ends_with('/') {
        return Err(ApiError::invalid_input(
            "path must be relative without leading/trailing slash",
        ));
    }
    if path.contains('\\') {
        return Err(ApiError::invalid_input("path must not contain backslashes"));
    }
    if path.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(ApiError::invalid_input(
            "path must not contain control characters",
        ));
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(ApiError::invalid_input("path contains an invalid segment"));
        }
    }
    Ok(())
}

pub fn validate_markdown_path(path: &str) -> Result<(), ApiError> {
    validate_repo_path(path)?;
    let lower = path.to_ascii_lowercase();
    if !lower.ends_with(".md") && !lower.ends_with(".markdown") {
        return Err(ApiError::invalid_input(
            "document path must end in .md or .markdown",
        ));
    }
    Ok(())
}

pub fn validate_oid(oid: &str) -> Result<(), ApiError> {
    let valid_len = oid.len() == 40 || oid.len() == 64;
    if !valid_len || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ApiError::invalid_input("invalid Git object ID"));
    }
    Ok(())
}

pub fn validate_ref_name(name: &str) -> Result<(), ApiError> {
    if name.is_empty()
        || name.contains("..")
        || name.contains('\\')
        || name.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err(ApiError::invalid_input("invalid branch ref name"));
    }
    Ok(())
}

fn validate_publication_id(id: &str) -> Result<(), ApiError> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(ApiError::invalid_input("invalid publication_id"));
    }
    Ok(())
}

fn qualify_head_ref(name: &str) -> String {
    if name.starts_with("refs/heads/") {
        name.to_owned()
    } else {
        format!("refs/heads/{name}")
    }
}

pub fn detect_allowed_image_mime(path: &str, bytes: &[u8]) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".png") && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if (lower.ends_with(".jpg") || lower.ends_with(".jpeg"))
        && bytes.starts_with(&[0xff, 0xd8, 0xff])
    {
        return Some("image/jpeg");
    }
    if lower.ends_with(".gif") && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Some("image/gif");
    }
    if lower.ends_with(".webp")
        && bytes.len() >= 12
        && &bytes[0..4] == b"RIFF"
        && &bytes[8..12] == b"WEBP"
    {
        return Some("image/webp");
    }
    if lower.ends_with(".avif") && bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if brand == b"avif" || brand == b"avis" {
            return Some("image/avif");
        }
        if brand == b"mif1" && bytes.len() >= 16 {
            let box_len = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
            let end = box_len.min(bytes.len());
            let mut offset = 16;
            while offset + 4 <= end {
                let compat = &bytes[offset..offset + 4];
                if compat == b"avif" || compat == b"avis" {
                    return Some("image/avif");
                }
                offset += 4;
            }
        }
    }
    None
}
