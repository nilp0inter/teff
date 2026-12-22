mod common;

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS};
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use common::{
    ENGINE_REV, TEST_CLIENT_ID, TEST_KEY, TEST_ORIGIN, TestClock, make_assets_dir, make_router,
    response_json, start_stub_github,
};

#[tokio::test]
async fn security_headers_cache_policy_and_routing_isolation() {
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

    // Bootstrap is public, no-store, includes CSP & engine fields.
    let boot = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/bootstrap")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(boot.status(), StatusCode::OK);
    assert_eq!(boot.headers()[CACHE_CONTROL], "no-store");
    assert_eq!(boot.headers()[X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(boot.headers()[REFERRER_POLICY], "no-referrer");
    let csp = boot.headers()["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("script-src 'self' 'wasm-unsafe-eval'"));
    assert!(csp.contains("base-uri 'none'"));
    assert!(csp.contains("frame-ancestors 'none'"));
    let boot_json = response_json(boot).await;
    assert_eq!(boot_json["mode"], "hosted");
    assert_eq!(boot_json["engine_revision"], ENGINE_REV);

    // WASM served as application/wasm with immutable cache.
    let wasm = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/engine/{ENGINE_REV}/teff_wasm_bg.wasm"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wasm.status(), StatusCode::OK);
    assert_eq!(wasm.headers()[CONTENT_TYPE], "application/wasm");
    assert_eq!(
        wasm.headers()[CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );

    // engine-manifest.json and index.html are no-store.
    let manifest = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/engine-manifest.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(manifest.headers()[CACHE_CONTROL], "no-store");

    let index = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(index.headers()[CACHE_CONTROL], "no-store");

    // Never serve index.html for unknown API, auth, or asset paths.
    for unknown in ["/api/nope", "/auth/nope", "/missing.js", "/unknown-route"] {
        let r = app
            .clone()
            .oneshot(Request::builder().uri(unknown).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::NOT_FOUND, "path {unknown}");
    }

    // Auth body > 4 KiB fails with 413.
    let huge_auth = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/complete")
                .header("origin", TEST_ORIGIN)
                .header("x-teff-client", "browser")
                .header("content-type", "application/json")
                .body(Body::from(vec![b'x'; 5000]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(huge_auth.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn concurrency_limit_returns_server_busy() {
    let assets = make_assets_dir();
    let stub = start_stub_github().await;
    stub.state.lock().unwrap().hold_semaphore_ms = 250;
    let clock = TestClock::new(1_700_000_000);
    let app = make_router(
        assets.path(),
        TEST_ORIGIN,
        TEST_CLIENT_ID,
        TEST_KEY,
        &stub,
        clock,
        1,
    );

    let start = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/start")
                .header("origin", TEST_ORIGIN)
                .header("x-teff-client", "browser")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let oauth_cookie = common::extract_cookie(&start, "__Host-teff_oauth").unwrap();
    let start_json = response_json(start).await;
    let state = reqwest::Url::parse(start_json["authorize_url"].as_str().unwrap())
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();

    // First complete consumes the 1 semaphore slot during /user.
    let app_a = app.clone();
    let cookie_a = oauth_cookie.clone();
    let state_a = state.clone();
    let t1 = tokio::spawn(async move {
        app_a
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/complete")
                    .header("origin", TEST_ORIGIN)
                    .header("x-teff-client", "browser")
                    .header("content-type", "application/json")
                    .header("cookie", cookie_a)
                    .body(Body::from(
                        serde_json::json!({ "code": "c1", "state": state_a }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap()
    });
    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    let r2 = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/complete")
                .header("origin", TEST_ORIGIN)
                .header("x-teff-client", "browser")
                .header("content-type", "application/json")
                .header("cookie", oauth_cookie)
                .body(Body::from(
                    serde_json::json!({ "code": "c2", "state": state }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r2.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response_json(r2).await["code"], "server_busy");
    let _ = t1.await;
}
