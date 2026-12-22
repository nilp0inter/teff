#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tempfile::TempDir;
use tower::ServiceExt;

use teff_server::config::{Clock, Config, KEY_LEN};
use teff_server::{AppState, build_router};

pub const TEST_ORIGIN: &str = "https://teff.example.test";
pub const TEST_CLIENT_ID: &str = "Iv1.testclient";
pub const TEST_APP_SLUG: &str = "teff-test";
pub const TEST_SECRET: &str = "super-secret-client-value";
pub const TEST_KEY: [u8; KEY_LEN] = [0x42; KEY_LEN];
pub const ENGINE_REV: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[allow(dead_code)]
#[derive(Debug)]
pub struct TestClock {
    now: AtomicI64,
}

impl TestClock {
    pub fn new(initial: i64) -> Arc<Self> {
        Arc::new(Self {
            now: AtomicI64::new(initial),
        })
    }

    pub fn advance(&self, secs: i64) {
        self.now.fetch_add(secs, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now_secs(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
}

pub fn make_assets_dir() -> TempDir {
    let dir = TempDir::new().expect("assets tempdir");
    write_assets(dir.path());
    dir
}

pub fn write_assets(root: &Path) {
    fs::write(
        root.join("index.html"),
        "<!doctype html><html><body>teff</body></html>",
    )
    .unwrap();
    let engine_dir = root.join("engine").join(ENGINE_REV);
    fs::create_dir_all(&engine_dir).unwrap();
    fs::write(
        engine_dir.join("teff_wasm.js"),
        "export default async () => {};",
    )
    .unwrap();
    fs::write(engine_dir.join("teff_wasm_bg.wasm"), b"\0asm\x01\0\0\0").unwrap();
    fs::write(
        root.join("engine-manifest.json"),
        serde_json::json!({
            "engine_url": format!("/engine/{ENGINE_REV}/teff_wasm.js"),
            "engine_revision": ENGINE_REV,
        })
        .to_string(),
    )
    .unwrap();
    let assets_dir = root.join("assets");
    fs::create_dir_all(&assets_dir).unwrap();
    fs::write(assets_dir.join("app-abc123.js"), "console.log('teff');").unwrap();
}

#[derive(Clone)]
pub struct StubGitHub {
    pub origin: String,
    pub state: Arc<Mutex<StubState>>,
}

#[derive(Default)]
pub struct StubState {
    pub token_calls: usize,
    pub revoke_status: Option<StatusCode>,
    pub revoke_token_calls: usize,
    pub revoke_token_status: Option<StatusCode>,
    pub refresh_error: bool,
    pub viewer_permission: String,
    pub archived: bool,
    pub disabled: bool,
    pub commit_called: usize,
    pub redirect_next: bool,
    pub files: BTreeMap<String, (String, Vec<u8>)>, // path -> (mode, bytes)
    pub oversized_response: bool,
    pub tree_truncated: bool,
    pub last_graphql_vars: Option<serde_json::Value>,
    pub last_api_version: Option<String>,
    pub hold_semaphore_ms: u64,
}

pub async fn start_stub_github() -> StubGitHub {
    let state = Arc::new(Mutex::new(StubState {
        viewer_permission: "WRITE".into(),
        files: {
            let mut m = BTreeMap::new();
            m.insert("README.md".into(), ("100644".into(), b"# Hello\n".to_vec()));
            m.insert("exec.md".into(), ("100755".into(), b"# Exec\n".to_vec()));
            m.insert("link.md".into(), ("120000".into(), b"README.md".to_vec()));
            m.insert("submod".into(), ("160000".into(), b"".to_vec()));
            m.insert("submod/a.md".into(), ("100644".into(), b"# Sub\n".to_vec()));
            m.insert(
                "img/ok.png".into(),
                (
                    "100644".into(),
                    b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec(),
                ),
            );
            m.insert(
                "img/bad.svg".into(),
                ("100644".into(), b"<svg></svg>".to_vec()),
            );
            m.insert(
                "img/fake.png".into(),
                ("100644".into(), b"<html>not png</html>".to_vec()),
            );
            m
        },
        ..Default::default()
    }));
    let app = Router::new()
        .route("/login/oauth/access_token", post(stub_token))
        .route("/user", get(stub_user))
        .route("/applications/{client_id}/grant", delete(stub_revoke))
        .route("/applications/{client_id}/token", delete(stub_revoke_token))
        .route("/repos/{owner}/{repo}/git/commits/{oid}", get(stub_commit))
        .route("/repos/{owner}/{repo}/git/trees/{oid}", get(stub_tree))
        .route("/repos/{owner}/{repo}/git/blobs/{oid}", get(stub_blob))
        .route("/graphql", post(stub_graphql))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    StubGitHub {
        origin: format!("http://{addr}"),
        state,
    }
}

async fn stub_token(State(st): State<Arc<Mutex<StubState>>>, body: axum::body::Bytes) -> Response {
    let text = String::from_utf8_lossy(&body);
    let mut g = st.lock().unwrap();
    g.token_calls += 1;
    if text.contains("refresh_token") && g.refresh_error {
        return Json(serde_json::json!({ "error": "bad_refresh_token" })).into_response();
    }
    let seq = g.token_calls;
    Json(serde_json::json!({
        "access_token": format!("ghu_tok_{seq}"),
        "refresh_token": format!("ghr_ref_{seq}"),
        "expires_in": 3600,
        "refresh_token_expires_in": 604800
    }))
    .into_response()
}

async fn stub_user(State(st): State<Arc<Mutex<StubState>>>, headers: HeaderMap) -> Response {
    let delay = st.lock().unwrap().hold_semaphore_ms;
    if delay > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
    }
    if !headers.contains_key(AUTHORIZATION) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let ver = headers
        .get("x-github-api-version")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    st.lock().unwrap().last_api_version = ver;
    Json(serde_json::json!({
        "id": 4242,
        "node_id": "U_kgDO4242",
        "login": "octocat"
    }))
    .into_response()
}

async fn stub_revoke(State(st): State<Arc<Mutex<StubState>>>) -> Response {
    let status = st
        .lock()
        .unwrap()
        .revoke_status
        .unwrap_or(StatusCode::NO_CONTENT);
    status.into_response()
}

async fn stub_revoke_token(State(st): State<Arc<Mutex<StubState>>>) -> Response {
    let mut g = st.lock().unwrap();
    g.revoke_token_calls += 1;
    let status = g.revoke_token_status.unwrap_or(StatusCode::NO_CONTENT);
    status.into_response()
}

async fn stub_commit(
    State(st): State<Arc<Mutex<StubState>>>,
    AxumPath((_o, _r, oid)): AxumPath<(String, String, String)>,
) -> Response {
    let mut g = st.lock().unwrap();
    if g.redirect_next {
        g.redirect_next = false;
        return (
            StatusCode::FOUND,
            [("location", "https://evil.example.test/steal")],
            "",
        )
            .into_response();
    }
    Json(serde_json::json!({
        "sha": oid,
        "tree": { "sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" }
    }))
    .into_response()
}

async fn stub_tree(
    State(st): State<Arc<Mutex<StubState>>>,
    AxumPath((_o, _r, tree_oid)): AxumPath<(String, String, String)>,
) -> Response {
    let g = st.lock().unwrap();
    if g.tree_truncated {
        return Json(serde_json::json!({ "sha": tree_oid, "truncated": true, "tree": [] }))
            .into_response();
    }
    let mut entries = Vec::new();
    let prefix = match tree_oid.as_str() {
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" => "",
        "1111111111111111111111111111111111111111" => "img/",
        _ => "",
    };
    if prefix.is_empty() {
        entries.push(serde_json::json!({
            "path": "img", "mode": "040000", "type": "tree", "sha": "1111111111111111111111111111111111111111"
        }));
        entries.push(serde_json::json!({
            "path": "submod", "mode": "160000", "type": "commit", "sha": "2222222222222222222222222222222222222222"
        }));
        for (p, (mode, bytes)) in &g.files {
            if !p.contains('/') && p != "submod" {
                let kind = "blob";
                entries.push(serde_json::json!({
                    "path": p, "mode": mode, "type": kind,
                    "sha": format!("{:040x}", p.len() + bytes.len()),
                    "size": bytes.len(),
                }));
            }
        }
    } else {
        for (p, (mode, bytes)) in &g.files {
            if let Some(name) = p.strip_prefix(prefix) {
                entries.push(serde_json::json!({
                    "path": name, "mode": mode, "type": "blob",
                    "sha": format!("{:040x}", p.len() + 100),
                    "size": bytes.len(),
                }));
            }
        }
    }
    Json(serde_json::json!({ "sha": tree_oid, "truncated": false, "tree": entries }))
        .into_response()
}

async fn stub_blob(
    State(st): State<Arc<Mutex<StubState>>>,
    AxumPath((_o, _r, oid)): AxumPath<(String, String, String)>,
) -> Response {
    let g = st.lock().unwrap();
    if g.oversized_response {
        return (
            StatusCode::OK,
            [(CONTENT_TYPE, "application/octet-stream")],
            vec![b'a'; 6 * 1024 * 1024],
        )
            .into_response();
    }
    for (p, (_, bytes)) in &g.files {
        let expected_root = format!("{:040x}", p.len() + bytes.len());
        let expected_sub = format!("{:040x}", p.len() + 100);
        if oid == expected_root || oid == expected_sub {
            return (
                StatusCode::OK,
                [(CONTENT_TYPE, "application/octet-stream")],
                bytes.clone(),
            )
                .into_response();
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn stub_graphql(
    State(st): State<Arc<Mutex<StubState>>>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let q = req["query"].as_str().unwrap_or("");
    let vars = req
        .get("variables")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let delay = {
        let mut g = st.lock().unwrap();
        g.last_api_version = headers
            .get("x-github-api-version")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        g.last_graphql_vars = Some(vars.clone());
        g.hold_semaphore_ms
    };
    if delay > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
    }
    let mut g = st.lock().unwrap();
    if q.contains("createCommitOnBranch") {
        g.commit_called += 1;
        return Json(serde_json::json!({
            "data": { "createCommitOnBranch": { "commit": { "oid": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "url": "https://github.com/acme/docs/commit/1" } } }
        }))
        .into_response();
    }
    if q.contains("createPullRequest") {
        return Json(serde_json::json!({
            "data": { "createPullRequest": { "pullRequest": { "id": "PR_1", "number": 7, "url": "https://github.com/acme/docs/pull/7", "state": "OPEN" } } }
        }))
        .into_response();
    }
    if q.contains("repository { id }") {
        let ref_id = vars["id"].as_str().unwrap_or("");
        let (name, prefix) = match ref_id {
            "REF_teff" => ("teff/4242/pub-123", "refs/heads/"),
            "REF_tag" => ("v1.0.0", "refs/tags/"),
            _ => ("main", "refs/heads/"),
        };
        return Json(serde_json::json!({
            "data": { "node": { "id": ref_id, "prefix": prefix, "name": name, "repository": { "id": "R_1" } } }
        }))
        .into_response();
    }
    if q.contains("createRef") {
        let name = vars["name"].as_str().unwrap_or("");
        return Json(serde_json::json!({
            "data": { "createRef": { "ref": { "id": "REF_new", "name": name, "target": { "oid": vars["oid"] } } } }
        }))
        .into_response();
    }
    if q.contains("node(id:") || q.contains("repository(owner:") {
        let repo = serde_json::json!({
            "id": "R_1",
            "name": "docs",
            "nameWithOwner": "acme/docs",
            "isEmpty": false,
            "isArchived": g.archived,
            "isDisabled": g.disabled,
            "viewerPermission": g.viewer_permission,
            "owner": { "login": "acme" },
            "defaultBranchRef": { "name": "main" }
        });
        let field = if q.contains("node(id:") {
            "node"
        } else {
            "repository"
        };
        return Json(serde_json::json!({ "data": { field: repo } })).into_response();
    }
    Json(serde_json::json!({ "data": {} })).into_response()
}

pub fn make_router(
    assets: &Path,
    origin: &str,
    client_id: &str,
    key: [u8; KEY_LEN],
    stub: &StubGitHub,
    clock: Arc<dyn Clock>,
    max_upstream: usize,
) -> axum::Router {
    let config = Config::for_testing(
        origin,
        assets.to_path_buf(),
        client_id,
        TEST_APP_SLUG,
        TEST_SECRET,
        key,
        &stub.origin,
        &stub.origin,
        max_upstream,
        clock,
    )
    .expect("valid test config");
    build_router(AppState::new(config).unwrap())
}

pub fn extract_cookie(resp: &Response, name: &str) -> Option<String> {
    for val in resp.headers().get_all(SET_COOKIE) {
        let s = val.to_str().ok()?;
        let kv = s.split(';').next()?;
        if let Some((k, v)) = kv.split_once('=')
            && k == name
            && !v.is_empty()
        {
            return Some(format!("{k}={v}"));
        }
    }
    None
}

pub fn extract_set_cookies(resp: &Response) -> Vec<String> {
    resp.headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(str::to_owned))
        .collect()
}

pub async fn response_json(resp: Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

pub async fn login_flow(
    app: &axum::Router,
    origin: &str,
    auth_cookie_name: &str,
    oauth_cookie_name: &str,
) -> (String, String, String) {
    let start_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/start")
                .header("origin", origin)
                .header("x-teff-client", "browser")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(start_resp.status(), StatusCode::OK);
    let oauth_cookie = extract_cookie(&start_resp, oauth_cookie_name).unwrap();
    let start_json = response_json(start_resp).await;
    let auth_url = reqwest::Url::parse(start_json["authorize_url"].as_str().unwrap()).unwrap();
    let state = auth_url
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();

    let complete_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/complete")
                .header("origin", origin)
                .header("x-teff-client", "browser")
                .header("content-type", "application/json")
                .header(COOKIE, oauth_cookie)
                .body(Body::from(
                    serde_json::json!({ "code": "code1", "state": state }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(complete_resp.status(), StatusCode::OK);
    let auth_cookie = extract_cookie(&complete_resp, auth_cookie_name).unwrap();
    let json = response_json(complete_resp).await;
    let csrf = json["csrf_token"].as_str().unwrap().to_owned();
    let user_id = json["user"]["id"].as_str().unwrap().to_owned();
    (auth_cookie, csrf, user_id)
}

pub fn pad_b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}
