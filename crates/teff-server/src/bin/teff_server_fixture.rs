//! Development and E2E test fixture for hosted Teff.
//!
//! Starts two production `teff-server` routers and one synthetic GitHub
//! provider on separate loopback ports. Provider endpoints offer explicit
//! synthetic account authorization, and fixture-only controls run on the
//! provider listener guarded by an ephemeral test-control token.
//!
//! Never compiled into the production `teff-server` binary.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clap::Parser;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

use teff_server::config::{Clock, Config, KEY_LEN, SystemClock};
use teff_server::{AppState, build_router};

#[derive(Parser)]
struct Args {
    /// Path to built hosted UI assets (must contain index.html and engine-manifest.json).
    #[arg(long, default_value = "crates/teff-desktop/ui/dist-hosted")]
    assets_dir: PathBuf,
    /// Optional fixed port for router A (default ephemeral).
    #[arg(long, default_value_t = 0)]
    port_a: u16,
    /// Optional fixed port for router B (default ephemeral).
    #[arg(long, default_value_t = 0)]
    port_b: u16,
    /// Optional fixed port for synthetic GitHub provider (default ephemeral).
    #[arg(long, default_value_t = 0)]
    provider_port: u16,
}

#[derive(Clone, Debug)]
struct FakeUser {
    id: u64,
    node_id: String,
    login: String,
}

#[derive(Clone, Debug)]
struct FakeBlob {
    oid: String,
    mode: String,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
struct FakeCommit {
    oid: String,
    parent_oids: Vec<String>,
    author_node_id: String,
    author_login: String,
    message_headline: String,
    message_body: String,
    tree: BTreeMap<String, FakeBlob>,
    tree_oid: String,
    committed_date: String,
}

#[derive(Clone, Debug)]
struct FakePullRequest {
    id: String,
    number: u64,
    url: String,
    state: String,
    merged: bool,
    title: String,
    body: String,
    base_ref: String,
    head_ref: String,
    head_sha: String,
    author_node_id: String,
}

#[derive(Clone, Debug)]
struct FakeRepo {
    id: String,
    owner: String,
    name: String,
    default_branch: String,
    is_empty: bool,
    is_archived: bool,
    is_disabled: bool,
    viewer_permission: String,
    refs: BTreeMap<String, (String, String)>, // ref_name -> (ref_id, head_oid)
    commits: BTreeMap<String, FakeCommit>,
    pulls: Vec<FakePullRequest>,
}

#[derive(Default)]
struct ProviderStore {
    users: BTreeMap<String, FakeUser>,           // login -> user
    codes: BTreeMap<String, (FakeUser, String)>, // code -> (user, redirect_uri)
    tokens: BTreeMap<String, FakeUser>,          // access_token -> user
    refresh_tokens: BTreeMap<String, FakeUser>,  // refresh_token -> user
    repos: BTreeMap<String, FakeRepo>,           // repo_id -> repo
    faults: Vec<InjectedFault>,
    seq: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct InjectedFault {
    target: String, // "create_commit" | "create_pull_request" | "refresh" | "revoke" | "create_ref"
    kind: String,   // "reject" | "drop_after_apply" | "rate_limit"
}

struct RunningRouter {
    shutdown: Option<oneshot::Sender<()>>,
    config: Config,
    addr: SocketAddr,
}

#[derive(Clone)]
struct FixtureState {
    control_token: String,
    provider: Arc<Mutex<ProviderStore>>,
    provider_origin: String,
    router_a: Arc<tokio::sync::Mutex<RunningRouter>>,
    router_b: Arc<tokio::sync::Mutex<RunningRouter>>,
}

fn sha1_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(40);
    for byte in &digest[..20] {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn compute_tree_oid(tree: &BTreeMap<String, FakeBlob>) -> String {
    let mut hasher = Sha256::new();
    for (k, v) in tree {
        hasher.update(k.as_bytes());
        hasher.update(b":");
        hasher.update(v.oid.as_bytes());
        hasher.update(b";");
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(40);
    for byte in &digest[..20] {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn seed_store() -> ProviderStore {
    let mut store = ProviderStore::default();
    let alice = FakeUser {
        id: 1001,
        node_id: "U_kgDOAlice".into(),
        login: "alice".into(),
    };
    let bob = FakeUser {
        id: 1002,
        node_id: "U_kgDOBob".into(),
        login: "bob".into(),
    };
    store.users.insert("alice".into(), alice.clone());
    store.users.insert("bob".into(), bob);

    let readme = b"# Welcome to Teff\n\nInitial document.\n".to_vec();
    let img = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90wS\xde".to_vec();
    let mut tree = BTreeMap::new();
    tree.insert(
        "README.md".into(),
        FakeBlob {
            oid: sha1_hex(&readme),
            mode: "100644".into(),
            bytes: readme,
        },
    );
    tree.insert(
        "images/dot.png".into(),
        FakeBlob {
            oid: sha1_hex(&img),
            mode: "100644".into(),
            bytes: img,
        },
    );
    let tree_oid = compute_tree_oid(&tree);
    let init_oid = sha1_hex(b"init-commit-1");
    let commit = FakeCommit {
        oid: init_oid.clone(),
        parent_oids: Vec::new(),
        author_node_id: alice.node_id.clone(),
        author_login: alice.login.clone(),
        message_headline: "Initial commit".into(),
        message_body: String::new(),
        tree,
        tree_oid,
        committed_date: "2026-12-01T00:00:00Z".into(),
    };
    let mut commits = BTreeMap::new();
    commits.insert(init_oid.clone(), commit);
    let mut refs = BTreeMap::new();
    refs.insert("main".into(), ("REF_main".into(), init_oid));
    store.repos.insert(
        "R_kgDOTest1".into(),
        FakeRepo {
            id: "R_kgDOTest1".into(),
            owner: "acme".into(),
            name: "docs".into(),
            default_branch: "main".into(),
            is_empty: false,
            is_archived: false,
            is_disabled: false,
            viewer_permission: "WRITE".into(),
            refs,
            commits,
            pulls: Vec::new(),
        },
    );
    store
}

fn spawn_router(
    config: Config,
    addr: SocketAddr,
) -> tokio::io::Result<(SocketAddr, oneshot::Sender<()>)> {
    let std_listener = std::net::TcpListener::bind(addr)?;
    std_listener.set_nonblocking(true)?;
    let local_addr = std_listener.local_addr()?;
    let state = AppState::new(config).expect("fixture router state");
    let (tx, rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let listener = tokio::net::TcpListener::from_std(std_listener).expect("tokio listener");
        let _ = axum::serve(listener, build_router(state))
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            })
            .await;
    });
    Ok((local_addr, tx))
}

#[derive(Deserialize)]
struct AuthQuery {
    redirect_uri: String,
    state: String,
}

async fn authorize_page(
    State(st): State<FixtureState>,
    Query(q): Query<AuthQuery>,
) -> Html<String> {
    let users: Vec<String> = {
        let guard = st.provider.lock().unwrap();
        guard.users.keys().cloned().collect()
    };
    let mut buttons = String::new();
    for login in users {
        buttons.push_str(&format!(
            r#"<form method="post" action="/login/oauth/approve"><input type="hidden" name="login" value="{login}"><input type="hidden" name="redirect_uri" value="{}"><input type="hidden" name="state" value="{}"><button type="submit">Authorize as {login}</button></form>"#,
            q.redirect_uri, q.state
        ));
    }
    Html(format!(
        "<!doctype html><html><body><h1>Synthetic GitHub</h1>{buttons}</body></html>"
    ))
}

#[derive(Deserialize)]
struct ApproveForm {
    login: String,
    redirect_uri: String,
    state: String,
}

async fn approve_form(
    State(st): State<FixtureState>,
    axum::extract::Form(form): axum::extract::Form<ApproveForm>,
) -> Response {
    let code = {
        let mut guard = st.provider.lock().unwrap();
        let Some(user) = guard.users.get(&form.login).cloned() else {
            return (StatusCode::BAD_REQUEST, "unknown user").into_response();
        };
        guard.seq += 1;
        let code = format!("code_{}_{}", form.login, guard.seq);
        guard
            .codes
            .insert(code.clone(), (user, form.redirect_uri.clone()));
        code
    };
    let sep = if form.redirect_uri.contains('?') {
        '&'
    } else {
        '?'
    };
    Redirect::to(&format!(
        "{}{sep}code={code}&state={}",
        form.redirect_uri, form.state
    ))
    .into_response()
}

#[derive(Deserialize)]
struct TokenForm {
    grant_type: Option<String>,
    code: Option<String>,
    refresh_token: Option<String>,
}

async fn access_token(State(st): State<FixtureState>, body: axum::body::Bytes) -> Response {
    let parsed: TokenForm = {
        let mut map = BTreeMap::new();
        for pair in String::from_utf8_lossy(&body).split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                map.insert(k.to_owned(), v.to_owned());
            }
        }
        TokenForm {
            grant_type: map.get("grant_type").cloned(),
            code: map.get("code").cloned(),
            refresh_token: map.get("refresh_token").cloned(),
        }
    };
    let mut guard = st.provider.lock().unwrap();
    if parsed.grant_type.as_deref() == Some("refresh_token") {
        if let Some(pos) = guard.faults.iter().position(|f| f.target == "refresh") {
            let fault = guard.faults.remove(pos);
            if fault.kind == "reject" {
                return (
                    StatusCode::OK,
                    Json(serde_json::json!({ "error": "bad_refresh_token" })),
                )
                    .into_response();
            }
            return (StatusCode::BAD_GATEWAY, "injected drop").into_response();
        }
        let Some(rt) = parsed.refresh_token else {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "missing" })),
            )
                .into_response();
        };
        let Some(user) = guard.refresh_tokens.remove(&rt) else {
            return (
                StatusCode::OK,
                Json(serde_json::json!({ "error": "bad_refresh_token" })),
            )
                .into_response();
        };
        guard.seq += 1;
        let at = format!("ghu_at_{}_{}", user.login, guard.seq);
        let new_rt = format!("ghr_rt_{}_{}", user.login, guard.seq);
        guard.tokens.insert(at.clone(), user.clone());
        guard.refresh_tokens.insert(new_rt.clone(), user);
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "access_token": at,
                "refresh_token": new_rt,
                "expires_in": 28800,
                "refresh_token_expires_in": 604800
            })),
        )
            .into_response();
    }
    let Some(code) = parsed.code else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "missing_code" })),
        )
            .into_response();
    };
    let Some((user, _)) = guard.codes.remove(&code) else {
        return (
            StatusCode::OK,
            Json(serde_json::json!({ "error": "bad_verification_code" })),
        )
            .into_response();
    };
    guard.seq += 1;
    let at = format!("ghu_at_{}_{}", user.login, guard.seq);
    let rt = format!("ghr_rt_{}_{}", user.login, guard.seq);
    guard.tokens.insert(at.clone(), user.clone());
    guard.refresh_tokens.insert(rt.clone(), user);
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "access_token": at,
            "refresh_token": rt,
            "expires_in": 28800,
            "refresh_token_expires_in": 604800
        })),
    )
        .into_response()
}

fn auth_user(headers: &HeaderMap, store: &ProviderStore) -> Option<FakeUser> {
    let header = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let token = header.strip_prefix("Bearer ")?;
    store.tokens.get(token).cloned()
}

async fn get_user(State(st): State<FixtureState>, headers: HeaderMap) -> Response {
    let guard = st.provider.lock().unwrap();
    let Some(user) = auth_user(&headers, &guard) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "message": "bad credentials" })),
        )
            .into_response();
    };
    Json(serde_json::json!({
        "id": user.id,
        "node_id": user.node_id,
        "login": user.login,
    }))
    .into_response()
}

async fn delete_grant(State(st): State<FixtureState>) -> Response {
    let mut guard = st.provider.lock().unwrap();
    if let Some(pos) = guard.faults.iter().position(|f| f.target == "revoke") {
        guard.faults.remove(pos);
        return (StatusCode::BAD_GATEWAY, "injected failure").into_response();
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn installations(State(st): State<FixtureState>, headers: HeaderMap) -> Response {
    let guard = st.provider.lock().unwrap();
    if auth_user(&headers, &guard).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(serde_json::json!({
        "total_count": 1,
        "installations": [{ "id": 1, "account": { "login": "acme" } }]
    }))
    .into_response()
}

async fn installation_repos(State(st): State<FixtureState>, headers: HeaderMap) -> Response {
    let guard = st.provider.lock().unwrap();
    if auth_user(&headers, &guard).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let repos: Vec<serde_json::Value> = guard
        .repos
        .values()
        .map(|r| {
            serde_json::json!({
                "node_id": r.id,
                "name": r.name,
                "full_name": format!("{}/{}", r.owner, r.name),
                "owner": { "login": r.owner },
                "default_branch": r.default_branch,
                "archived": r.is_archived,
                "disabled": r.is_disabled,
            })
        })
        .collect();
    Json(serde_json::json!({ "total_count": repos.len(), "repositories": repos })).into_response()
}

async fn rest_commit(
    State(st): State<FixtureState>,
    Path((_owner, _repo, oid)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    let guard = st.provider.lock().unwrap();
    if auth_user(&headers, &guard).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    for repo in guard.repos.values() {
        if let Some(c) = repo.commits.get(&oid) {
            let parents: Vec<_> = c
                .parent_oids
                .iter()
                .map(|p| serde_json::json!({ "sha": p }))
                .collect();
            return Json(serde_json::json!({
                "sha": c.oid,
                "tree": { "sha": c.tree_oid },
                "parents": parents,
                "message": if c.message_body.is_empty() {
                    c.message_headline.clone()
                } else {
                    format!("{}\n\n{}", c.message_headline, c.message_body)
                },
                "author": { "name": c.author_login, "date": c.committed_date },
            }))
            .into_response();
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn rest_tree(
    State(st): State<FixtureState>,
    Path((_owner, _repo, tree_oid)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    let guard = st.provider.lock().unwrap();
    if auth_user(&headers, &guard).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    for repo in guard.repos.values() {
        for commit in repo.commits.values() {
            if commit.tree_oid == tree_oid {
                let entries: Vec<_> = commit
                    .tree
                    .iter()
                    .map(|(p, b)| {
                        serde_json::json!({
                            "path": p,
                            "mode": b.mode,
                            "type": "blob",
                            "sha": b.oid,
                            "size": b.bytes.len(),
                        })
                    })
                    .collect();
                return Json(
                    serde_json::json!({ "sha": tree_oid, "truncated": false, "tree": entries }),
                )
                .into_response();
            }
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn rest_blob(
    State(st): State<FixtureState>,
    Path((_owner, _repo, blob_oid)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    let guard = st.provider.lock().unwrap();
    if auth_user(&headers, &guard).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    for repo in guard.repos.values() {
        for commit in repo.commits.values() {
            for blob in commit.tree.values() {
                if blob.oid == blob_oid {
                    return (
                        StatusCode::OK,
                        [(CONTENT_TYPE, "application/octet-stream")],
                        blob.bytes.clone(),
                    )
                        .into_response();
                }
            }
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn rest_pulls(
    State(st): State<FixtureState>,
    Path((_owner, _repo)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let guard = st.provider.lock().unwrap();
    if auth_user(&headers, &guard).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let pulls: Vec<_> = guard
        .repos
        .values()
        .flat_map(|r| r.pulls.iter())
        .map(|p| {
            serde_json::json!({
                "node_id": p.id,
                "number": p.number,
                "html_url": p.url,
                "state": p.state,
                "merged_at": if p.merged { Some("2026-12-01T00:00:00Z") } else { None::<&str> },
                "title": p.title,
                "body": p.body,
                "base": { "ref": p.base_ref },
                "head": { "ref": p.head_ref, "sha": p.head_sha },
                "user": { "node_id": p.author_node_id },
            })
        })
        .collect();
    Json(pulls).into_response()
}

#[derive(Deserialize)]
struct GraphqlRequest {
    query: String,
    #[serde(default)]
    variables: serde_json::Value,
}

async fn graphql(
    State(st): State<FixtureState>,
    headers: HeaderMap,
    Json(req): Json<GraphqlRequest>,
) -> Response {
    let mut guard = st.provider.lock().unwrap();
    let Some(user) = auth_user(&headers, &guard) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let q = req.query.as_str();
    if q.contains("createRef") {
        if let Some(pos) = guard.faults.iter().position(|f| f.target == "create_ref") {
            guard.faults.remove(pos);
            return Json(serde_json::json!({ "errors": [{ "message": "injected ref failure" }] }))
                .into_response();
        }
        let repo_id = req.variables["repoId"].as_str().unwrap_or("");
        let name = req.variables["name"]
            .as_str()
            .unwrap_or("")
            .strip_prefix("refs/heads/")
            .unwrap_or("");
        let oid = req.variables["oid"].as_str().unwrap_or("");
        let Some(repo) = guard.repos.get_mut(repo_id) else {
            return Json(serde_json::json!({ "errors": [{ "type": "NOT_FOUND", "message": "repo not found" }] })).into_response();
        };
        if repo.refs.contains_key(name) {
            return Json(
                serde_json::json!({ "errors": [{ "message": "Reference already exists" }] }),
            )
            .into_response();
        }
        let ref_id = format!("REF_{name}");
        repo.refs
            .insert(name.to_owned(), (ref_id.clone(), oid.to_owned()));
        return Json(serde_json::json!({
            "data": { "createRef": { "ref": { "id": ref_id, "name": name, "target": { "oid": oid } } } }
        }))
        .into_response();
    }
    if q.contains("createCommitOnBranch") {
        let input = &req.variables["input"];
        let ref_id = input
            .pointer("/branch/id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let expected_head = input
            .get("expectedHeadOid")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let headline = input
            .pointer("/message/headline")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let body = input
            .pointer("/message/body")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let fault = guard
            .faults
            .iter()
            .position(|f| f.target == "create_commit")
            .map(|p| guard.faults.remove(p));
        if fault.as_ref().is_some_and(|f| f.kind == "reject") {
            return Json(serde_json::json!({ "errors": [{ "type": "FORBIDDEN", "message": "branch rule rejected" }] })).into_response();
        }
        if fault.as_ref().is_some_and(|f| f.kind == "rate_limit") {
            return StatusCode::TOO_MANY_REQUESTS.into_response();
        }
        let seq = {
            guard.seq += 1;
            guard.seq
        };
        let mut applied = None;
        for repo in guard.repos.values_mut() {
            if let Some((ref_name, (_, cur_oid))) = repo
                .refs
                .iter()
                .find(|(_, (rid, _))| rid == ref_id)
                .map(|(k, v)| (k.clone(), v.clone()))
            {
                if cur_oid != expected_head {
                    return Json(serde_json::json!({ "errors": [{ "message": "expectedHeadOid does not match current head" }] })).into_response();
                }
                let mut tree = repo
                    .commits
                    .get(&cur_oid)
                    .map(|c| c.tree.clone())
                    .unwrap_or_default();
                if let Some(adds) = input
                    .pointer("/fileChanges/additions")
                    .and_then(|v| v.as_array())
                {
                    for add in adds {
                        let path = add["path"].as_str().unwrap_or("");
                        let bytes = STANDARD
                            .decode(add["contents"].as_str().unwrap_or(""))
                            .unwrap_or_default();
                        tree.insert(
                            path.to_owned(),
                            FakeBlob {
                                oid: sha1_hex(&bytes),
                                mode: "100644".into(),
                                bytes,
                            },
                        );
                    }
                }
                if let Some(dels) = input
                    .pointer("/fileChanges/deletions")
                    .and_then(|v| v.as_array())
                {
                    for del in dels {
                        if let Some(path) = del["path"].as_str() {
                            tree.remove(path);
                        }
                    }
                }
                let tree_oid = compute_tree_oid(&tree);
                let new_oid = sha1_hex(format!("commit-{seq}-{headline}").as_bytes());
                repo.commits.insert(
                    new_oid.clone(),
                    FakeCommit {
                        oid: new_oid.clone(),
                        parent_oids: vec![cur_oid],
                        author_node_id: user.node_id.clone(),
                        author_login: user.login.clone(),
                        message_headline: headline.to_owned(),
                        message_body: body.to_owned(),
                        tree,
                        tree_oid,
                        committed_date: "2026-12-21T00:00:00Z".into(),
                    },
                );
                repo.refs
                    .insert(ref_name, (ref_id.to_owned(), new_oid.clone()));
                applied = Some((
                    new_oid,
                    format!(
                        "https://github.com/{}/{}/commit/{seq}",
                        repo.owner, repo.name
                    ),
                ));
                break;
            }
        }
        if fault.as_ref().is_some_and(|f| f.kind == "drop_after_apply") {
            return StatusCode::BAD_GATEWAY.into_response();
        }
        let Some((oid, url)) = applied else {
            return Json(serde_json::json!({ "errors": [{ "type": "NOT_FOUND", "message": "ref not found" }] })).into_response();
        };
        return Json(serde_json::json!({ "data": { "createCommitOnBranch": { "commit": { "oid": oid, "url": url } } } })).into_response();
    }
    if q.contains("createPullRequest") {
        let fault = guard
            .faults
            .iter()
            .position(|f| f.target == "create_pull_request")
            .map(|p| guard.faults.remove(p));
        if fault.as_ref().is_some_and(|f| f.kind == "reject") {
            return Json(serde_json::json!({ "errors": [{ "message": "PR creation failed" }] }))
                .into_response();
        }
        let input = &req.variables["input"];
        let repo_id = input["repositoryId"].as_str().unwrap_or("");
        let base_ref = input["baseRefName"].as_str().unwrap_or("");
        let head_ref = input["headRefName"].as_str().unwrap_or("");
        let title = input["title"].as_str().unwrap_or("");
        let body = input["body"].as_str().unwrap_or("");
        let Some(repo) = guard.repos.get_mut(repo_id) else {
            return Json(serde_json::json!({ "errors": [{ "type": "NOT_FOUND", "message": "repo not found" }] })).into_response();
        };
        let num = repo.pulls.len() as u64 + 1;
        let head_sha = repo
            .refs
            .get(head_ref)
            .map(|(_, o)| o.clone())
            .unwrap_or_default();
        let pr = FakePullRequest {
            id: format!("PR_{num}"),
            number: num,
            url: format!("https://github.com/{}/{}/pull/{num}", repo.owner, repo.name),
            state: "open".into(),
            merged: false,
            title: title.to_owned(),
            body: body.to_owned(),
            base_ref: base_ref.to_owned(),
            head_ref: head_ref.to_owned(),
            head_sha,
            author_node_id: user.node_id,
        };
        let resp = serde_json::json!({
            "data": { "createPullRequest": { "pullRequest": { "id": pr.id, "number": pr.number, "url": pr.url, "state": "OPEN" } } }
        });
        repo.pulls.push(pr);
        if fault.as_ref().is_some_and(|f| f.kind == "drop_after_apply") {
            return StatusCode::BAD_GATEWAY.into_response();
        }
        return Json(resp).into_response();
    }
    if q.contains("ref(qualifiedName:") {
        let repo_id = req.variables["id"].as_str().unwrap_or("");
        let qualified = req.variables["ref"].as_str().unwrap_or("");
        let name = qualified.strip_prefix("refs/heads/").unwrap_or(qualified);
        let Some(repo) = guard.repos.get(repo_id) else {
            return Json(serde_json::json!({ "data": { "node": null } })).into_response();
        };
        if let Some((ref_id, head_oid)) = repo.refs.get(name) {
            let tree_oid = repo
                .commits
                .get(head_oid)
                .map(|c| c.tree_oid.as_str())
                .unwrap_or("");
            if q.contains("history(") {
                let mut nodes = Vec::new();
                let mut cur = Some(head_oid.clone());
                let limit = req.variables["first"].as_u64().unwrap_or(20) as usize;
                while let Some(oid) = cur
                    && nodes.len() < limit
                {
                    if let Some(c) = repo.commits.get(&oid) {
                        nodes.push(serde_json::json!({
                            "oid": c.oid,
                            "message": if c.message_body.is_empty() { c.message_headline.clone() } else { format!("{}\n\n{}", c.message_headline, c.message_body) },
                            "messageHeadline": c.message_headline,
                            "messageBody": c.message_body,
                            "committedDate": c.committed_date,
                            "parents": { "nodes": c.parent_oids.iter().map(|p| serde_json::json!({ "oid": p })).collect::<Vec<_>>() },
                            "author": { "name": c.author_login, "user": { "id": c.author_node_id, "login": c.author_login } },
                        }));
                        cur = c.parent_oids.first().cloned();
                    } else {
                        break;
                    }
                }
                return Json(serde_json::json!({
                    "data": { "node": { "ref": { "target": { "history": { "pageInfo": { "hasNextPage": false, "endCursor": null }, "nodes": nodes } } } } }
                })).into_response();
            }
            return Json(serde_json::json!({
                "data": { "node": { "ref": { "id": ref_id, "name": name, "target": { "oid": head_oid, "tree": { "oid": tree_oid } } } } }
            })).into_response();
        }
        return Json(serde_json::json!({ "data": { "node": { "ref": null } } })).into_response();
    }
    if q.contains("refs(refPrefix:") {
        let repo_id = req.variables["id"].as_str().unwrap_or("");
        let Some(repo) = guard.repos.get(repo_id) else {
            return Json(serde_json::json!({ "data": { "node": null } })).into_response();
        };
        let nodes: Vec<_> = repo
            .refs
            .iter()
            .map(|(name, (rid, oid))| {
                let tree_oid = repo.commits.get(oid).map(|c| c.tree_oid.as_str()).unwrap_or("");
                serde_json::json!({ "id": rid, "name": name, "target": { "oid": oid, "tree": { "oid": tree_oid } } })
            })
            .collect();
        return Json(serde_json::json!({
            "data": { "node": { "refs": { "pageInfo": { "hasNextPage": false }, "nodes": nodes } } }
        }))
        .into_response();
    }
    if q.contains("repository { id }") {
        let ref_id = req.variables["id"].as_str().unwrap_or("");
        for repo in guard.repos.values() {
            if let Some((name, _)) = repo.refs.iter().find(|(_, (rid, _))| rid == ref_id) {
                return Json(serde_json::json!({
                    "data": { "node": { "id": ref_id, "prefix": "refs/heads/", "name": name, "repository": { "id": repo.id } } }
                })).into_response();
            }
        }
        return Json(serde_json::json!({ "data": { "node": null } })).into_response();
    }
    if q.contains("node(id:") || q.contains("repository(owner:") {
        let repo = if let Some(id) = req.variables["id"].as_str() {
            guard.repos.get(id)
        } else {
            let o = req.variables["owner"].as_str().unwrap_or("");
            let n = req.variables["name"].as_str().unwrap_or("");
            guard.repos.values().find(|r| r.owner == o && r.name == n)
        };
        let Some(repo) = repo else {
            return Json(serde_json::json!({ "data": { "node": null, "repository": null } }))
                .into_response();
        };
        let val = serde_json::json!({
            "id": repo.id,
            "name": repo.name,
            "nameWithOwner": format!("{}/{}", repo.owner, repo.name),
            "isEmpty": repo.is_empty,
            "isArchived": repo.is_archived,
            "isDisabled": repo.is_disabled,
            "viewerPermission": repo.viewer_permission,
            "owner": { "login": repo.owner },
            "defaultBranchRef": { "name": repo.default_branch },
        });
        let field = if q.contains("node(id:") {
            "node"
        } else {
            "repository"
        };
        return Json(serde_json::json!({ "data": { field: val } })).into_response();
    }
    Json(serde_json::json!({ "errors": [{ "message": "unsupported synthetic graphql query" }] }))
        .into_response()
}

fn check_control_token(st: &FixtureState, headers: &HeaderMap) -> bool {
    headers
        .get("x-teff-test-token")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t == st.control_token)
}

async fn control_restart(
    State(st): State<FixtureState>,
    Path(which): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !check_control_token(&st, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let target = if which == "a" {
        &st.router_a
    } else {
        &st.router_b
    };
    let mut guard = target.lock().await;
    if let Some(tx) = guard.shutdown.take() {
        let _ = tx.send(());
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let Ok((addr, tx)) = spawn_router(guard.config.clone(), guard.addr) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    guard.addr = addr;
    guard.shutdown = Some(tx);
    Json(serde_json::json!({ "restarted": which, "url": format!("http://{addr}") })).into_response()
}

async fn control_fault(
    State(st): State<FixtureState>,
    headers: HeaderMap,
    Json(fault): Json<InjectedFault>,
) -> Response {
    if !check_control_token(&st, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    st.provider.lock().unwrap().faults.push(fault);
    Json(serde_json::json!({ "ok": true })).into_response()
}

async fn control_state(State(st): State<FixtureState>, headers: HeaderMap) -> Response {
    if !check_control_token(&st, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let guard = st.provider.lock().unwrap();
    let repos: serde_json::Map<String, serde_json::Value> = guard
        .repos
        .iter()
        .map(|(id, r)| {
            (
                id.clone(),
                serde_json::json!({
                    "refs": r.refs,
                    "commit_count": r.commits.len(),
                    "commits": r.commits.values().map(|c| serde_json::json!({
                        "oid": c.oid,
                        "parents": c.parent_oids,
                        "author_node_id": c.author_node_id,
                        "author_login": c.author_login,
                        "headline": c.message_headline,
                        "body": c.message_body,
                        "paths": c.tree.keys().collect::<Vec<_>>(),
                    })).collect::<Vec<_>>(),
                    "pulls": r.pulls.iter().map(|p| serde_json::json!({
                        "id": p.id, "number": p.number, "state": p.state, "head_ref": p.head_ref, "base_ref": p.base_ref, "title": p.title,
                    })).collect::<Vec<_>>(),
                }),
            )
        })
        .collect();
    Json(serde_json::json!({ "repos": repos, "provider_origin": st.provider_origin }))
        .into_response()
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    let provider_listener =
        tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], args.provider_port)))
            .await
            .expect("bind provider");
    let provider_addr = provider_listener.local_addr().unwrap();
    let provider_origin = format!("http://{provider_addr}");

    let mut key_a = [0u8; KEY_LEN];
    let mut key_b = [0u8; KEY_LEN];
    getrandom::fill(&mut key_a).unwrap();
    getrandom::fill(&mut key_b).unwrap();
    let control_token = teff_server::cookies::random_token_base64url(24).unwrap();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);

    // Reserve ports for routers A and B so public_url matches their exact origin.
    let probe_a =
        std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], args.port_a))).unwrap();
    let addr_a = probe_a.local_addr().unwrap();
    drop(probe_a);
    let probe_b =
        std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], args.port_b))).unwrap();
    let addr_b = probe_b.local_addr().unwrap();
    drop(probe_b);

    let cfg_a = Config::for_testing(
        &format!("http://{addr_a}"),
        args.assets_dir.clone(),
        "fixture-client-a",
        "teff-fixture-a",
        "fixture-secret-a",
        key_a,
        &provider_origin,
        &provider_origin,
        8,
        clock.clone(),
    )
    .expect("config a");
    let cfg_b = Config::for_testing(
        &format!("http://{addr_b}"),
        args.assets_dir,
        "fixture-client-b",
        "teff-fixture-b",
        "fixture-secret-b",
        key_b,
        &provider_origin,
        &provider_origin,
        8,
        clock.clone(),
    )
    .expect("config b");

    let (bound_a, tx_a) = spawn_router(cfg_a.clone(), addr_a).expect("start router a");
    let (bound_b, tx_b) = spawn_router(cfg_b.clone(), addr_b).expect("start router b");

    let st = FixtureState {
        control_token: control_token.clone(),
        provider: Arc::new(Mutex::new(seed_store())),
        provider_origin: provider_origin.clone(),
        router_a: Arc::new(tokio::sync::Mutex::new(RunningRouter {
            shutdown: Some(tx_a),
            config: cfg_a,
            addr: bound_a,
        })),
        router_b: Arc::new(tokio::sync::Mutex::new(RunningRouter {
            shutdown: Some(tx_b),
            config: cfg_b,
            addr: bound_b,
        })),
    };

    let app = Router::new()
        .route("/login/oauth/authorize", get(authorize_page))
        .route("/login/oauth/approve", post(approve_form))
        .route("/login/oauth/access_token", post(access_token))
        .route("/user", get(get_user))
        .route("/applications/{client_id}/grant", delete(delete_grant))
        .route("/user/installations", get(installations))
        .route(
            "/user/installations/{id}/repositories",
            get(installation_repos),
        )
        .route("/repos/{owner}/{repo}/git/commits/{oid}", get(rest_commit))
        .route("/repos/{owner}/{repo}/git/trees/{oid}", get(rest_tree))
        .route("/repos/{owner}/{repo}/git/blobs/{oid}", get(rest_blob))
        .route("/repos/{owner}/{repo}/pulls", get(rest_pulls))
        .route("/graphql", post(graphql))
        .route("/__fixture/restart/{which}", post(control_restart))
        .route("/__fixture/fault", post(control_fault))
        .route("/__fixture/state", get(control_state))
        .with_state(st);

    println!(
        "{}",
        serde_json::json!({
            "router_a": format!("http://{bound_a}"),
            "router_b": format!("http://{bound_b}"),
            "provider": provider_origin,
            "control_token": control_token,
        })
    );
    let _ = axum::serve(provider_listener, app).await;
}
