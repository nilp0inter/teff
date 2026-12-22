mod common;

use axum::body::Body;
use axum::http::header::COOKIE;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use common::{
    TEST_CLIENT_ID, TEST_KEY, TEST_ORIGIN, TestClock, login_flow, make_assets_dir, make_router,
    pad_b64, response_json, start_stub_github,
};

const OID: &str = "0123456789abcdef0123456789abcdef01234567";

async fn call_gh(
    app: &axum::Router,
    cookie: &str,
    csrf: &str,
    user_id: &str,
    payload: serde_json::Value,
) -> axum::response::Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github")
                .header("origin", TEST_ORIGIN)
                .header("x-csrf-token", csrf)
                .header("x-teff-expected-user", user_id)
                .header("content-type", "application/json")
                .header(COOKIE, cookie)
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn rejects_traversal_exec_symlink_submodule_and_bad_images() {
    let assets = make_assets_dir();
    let stub = start_stub_github().await;
    let clock = TestClock::new(1_700_000_000);
    let app = make_router(
        assets.path(),
        TEST_ORIGIN,
        TEST_CLIENT_ID,
        TEST_KEY,
        &stub,
        clock,
        8,
    );
    let (cookie, csrf, uid) =
        login_flow(&app, TEST_ORIGIN, "__Host-teff_auth", "__Host-teff_oauth").await;

    // Arbitrary op rejected.
    let bad_op = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({ "op": "graphql", "query": "{ viewer { login } }" }),
    )
    .await;
    assert_eq!(bad_op.status(), StatusCode::BAD_REQUEST);

    // Path traversal rejected.
    for bad_path in [
        "../secret.md",
        "/abs.md",
        "a\\b.md",
        "a//b.md",
        "a/./b.md",
        "bad.mdx",
    ] {
        let r = call_gh(
            &app,
            &cookie,
            &csrf,
            &uid,
            serde_json::json!({ "op": "document", "repository_id": "R_1", "commit_oid": OID, "path": bad_path }),
        )
        .await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST, "path {bad_path}");
    }

    // Executable mode 100755 rejected.
    let exec = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({ "op": "document", "repository_id": "R_1", "commit_oid": OID, "path": "exec.md" }),
    )
    .await;
    assert_eq!(exec.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Symlink rejected.
    let sym = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({ "op": "document", "repository_id": "R_1", "commit_oid": OID, "path": "link.md" }),
    )
    .await;
    assert_eq!(sym.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Submodule ancestor rejected.
    let sub = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({ "op": "document", "repository_id": "R_1", "commit_oid": OID, "path": "submod/a.md" }),
    )
    .await;
    assert_eq!(sub.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Valid PNG passes with image/png and uses API version 2026-03-10.
    let png = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({ "op": "asset", "repository_id": "R_1", "commit_oid": OID, "path": "img/ok.png" }),
    )
    .await;
    assert_eq!(png.status(), StatusCode::OK);
    assert_eq!(response_json(png).await["mime_type"], "image/png");
    assert_eq!(
        stub.state.lock().unwrap().last_api_version.as_deref(),
        Some("2026-03-10")
    );

    // SVG and spoofed PNG rejected.
    let svg = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({ "op": "asset", "repository_id": "R_1", "commit_oid": OID, "path": "img/bad.svg" }),
    )
    .await;
    assert_eq!(svg.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let fake = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({ "op": "asset", "repository_id": "R_1", "commit_oid": OID, "path": "img/fake.png" }),
    )
    .await;
    assert_eq!(fake.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Redirect refused.
    stub.state.lock().unwrap().redirect_next = true;
    let redir = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({ "op": "document", "repository_id": "R_1", "commit_oid": OID, "path": "README.md" }),
    )
    .await;
    assert_eq!(redir.status(), StatusCode::BAD_GATEWAY);

    // Truncated tree returns tree_limit_exceeded.
    stub.state.lock().unwrap().tree_truncated = true;
    let trunc = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({ "op": "tree", "repository_id": "R_1", "commit_oid": OID, "path": "" }),
    )
    .await;
    assert_eq!(trunc.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(response_json(trunc).await["code"], "tree_limit_exceeded");
    stub.state.lock().unwrap().tree_truncated = false;

    // Oversized upstream image returns payload_too_large.
    stub.state.lock().unwrap().oversized_response = true;
    let big = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({ "op": "asset", "repository_id": "R_1", "commit_oid": OID, "path": "img/ok.png" }),
    )
    .await;
    assert_eq!(big.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn publication_checks_permissions_corrupt_metadata_and_derives_branch_user() {
    let assets = make_assets_dir();
    let stub = start_stub_github().await;
    let clock = TestClock::new(1_700_000_000);
    let app = make_router(
        assets.path(),
        TEST_ORIGIN,
        TEST_CLIENT_ID,
        TEST_KEY,
        &stub,
        clock,
        8,
    );
    let (cookie, csrf, uid) =
        login_flow(&app, TEST_ORIGIN, "__Host-teff_auth", "__Host-teff_oauth").await;

    // Non-writable repo blocks mutation.
    stub.state.lock().unwrap().viewer_permission = "READ".into();
    let denied = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({
            "op": "create_commit",
            "repository_id": "R_1",
            "ref_id": "REF_main",
            "expected_head_oid": OID,
            "headline": "Update doc",
            "additions": [{ "path": "README.md", "contents_base64": pad_b64(b"# Valid\n") }],
            "deletions": []
        }),
    )
    .await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert_eq!(stub.state.lock().unwrap().commit_called, 0);

    // Writable repo: corrupt Teff metadata fails before mutation.
    stub.state.lock().unwrap().viewer_permission = "WRITE".into();
    let doc = teff_service::ByteDocument::from_bytes(b"Hello world\n".to_vec()).unwrap();
    let commented = doc
        .prepare(
            &doc.content_token(),
            teff_service::DocumentOperation::AddComment(&teff_service::AddCommentRequest {
                actor: "github:4242".to_owned(),
                start: 6,
                end: 11,
                text: "check".to_owned(),
            }),
        )
        .unwrap()
        .document;
    let mut corrupt = commented.into_bytes();
    let marker = b"<teff-review";
    let pos = corrupt
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("teff metadata present");
    corrupt[pos..pos + marker.len()].copy_from_slice(b"<broken-revi");
    let bad_doc = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({
            "op": "create_commit",
            "repository_id": "R_1",
            "ref_id": "REF_teff",
            "expected_head_oid": OID,
            "headline": "Update doc",
            "additions": [{ "path": "README.md", "contents_base64": pad_b64(&corrupt) }],
            "deletions": []
        }),
    )
    .await;
    assert_eq!(bad_doc.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(stub.state.lock().unwrap().commit_called, 0);

    // S2-A: direct commits outside refs/heads/teff/<user_id>/ are blocked by default.
    let direct_blocked = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({
            "op": "create_commit",
            "repository_id": "R_1",
            "ref_id": "REF_main",
            "expected_head_oid": OID,
            "headline": "Direct to main",
            "additions": [{ "path": "README.md", "contents_base64": pad_b64(b"# Updated\n") }],
            "deletions": []
        }),
    )
    .await;
    assert_eq!(direct_blocked.status(), StatusCode::FORBIDDEN);
    assert_eq!(stub.state.lock().unwrap().commit_called, 0);

    // Valid Markdown on user's teff branch passes and calls createCommitOnBranch.
    let ok_commit = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({
            "op": "create_commit",
            "repository_id": "R_1",
            "ref_id": "REF_teff",
            "expected_head_oid": OID,
            "headline": "Update README",
            "additions": [{ "path": "README.md", "contents_base64": pad_b64(b"# Updated\n") }],
            "deletions": []
        }),
    )
    .await;
    assert_eq!(ok_commit.status(), StatusCode::OK);
    assert_eq!(stub.state.lock().unwrap().commit_called, 1);

    // S2-A: create_ref rejects arbitrary ref_name without publication_id.
    let bad_ref = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({
            "op": "create_ref",
            "repository_id": "R_1",
            "expected_parent_oid": OID,
            "ref_name": "main"
        }),
    )
    .await;
    assert_eq!(bad_ref.status(), StatusCode::BAD_REQUEST);

    // create_ref with publication_id derives teff/<sealed_user_id>/<pub_id>.
    let ref_resp = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({
            "op": "create_ref",
            "repository_id": "R_1",
            "expected_parent_oid": OID,
            "publication_id": "pub-123"
        }),
    )
    .await;
    assert_eq!(ref_resp.status(), StatusCode::OK);
    assert_eq!(
        response_json(ref_resp).await["name"],
        "refs/heads/teff/4242/pub-123"
    );

    // S2-A: create_pull_request rejects head refs outside teff/<user_id>/.
    let bad_pr = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({
            "op": "create_pull_request",
            "repository_id": "R_1",
            "base_ref_name": "main",
            "head_ref_name": "other-branch",
            "title": "Nope"
        }),
    )
    .await;
    assert_eq!(bad_pr.status(), StatusCode::FORBIDDEN);

    let ok_pr = call_gh(
        &app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({
            "op": "create_pull_request",
            "repository_id": "R_1",
            "base_ref_name": "main",
            "head_ref_name": "teff/4242/pub-123",
            "title": "Update README"
        }),
    )
    .await;
    assert_eq!(ok_pr.status(), StatusCode::OK);

    // S2-A opt-in: TEFF_ALLOW_DIRECT_COMMITS=true allows commits on main, never tags.
    let mut cfg = teff_server::config::Config::for_testing(
        TEST_ORIGIN,
        assets.path().to_path_buf(),
        TEST_CLIENT_ID,
        common::TEST_APP_SLUG,
        common::TEST_SECRET,
        TEST_KEY,
        &stub.origin,
        &stub.origin,
        8,
        common::TestClock::new(1_700_000_000),
    )
    .unwrap();
    cfg.allow_direct_commits = true;
    let direct_app = teff_server::build_router(teff_server::AppState::new(cfg).unwrap());
    let direct_ok = call_gh(
        &direct_app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({
            "op": "create_commit",
            "repository_id": "R_1",
            "ref_id": "REF_main",
            "expected_head_oid": OID,
            "headline": "Direct allowed",
            "additions": [{ "path": "README.md", "contents_base64": pad_b64(b"# Direct\n") }],
            "deletions": []
        }),
    )
    .await;
    assert_eq!(direct_ok.status(), StatusCode::OK);
    let tag_blocked = call_gh(
        &direct_app,
        &cookie,
        &csrf,
        &uid,
        serde_json::json!({
            "op": "create_commit",
            "repository_id": "R_1",
            "ref_id": "REF_tag",
            "expected_head_oid": OID,
            "headline": "Tag blocked",
            "additions": [{ "path": "README.md", "contents_base64": pad_b64(b"# Tag\n") }],
            "deletions": []
        }),
    )
    .await;
    assert_eq!(tag_blocked.status(), StatusCode::FORBIDDEN);
}
