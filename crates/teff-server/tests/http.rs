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
    assert_eq!(boot.headers()["x-frame-options"], "DENY");
    assert_eq!(
        boot.headers()["permissions-policy"],
        "camera=(), microphone=(), geolocation=(), payment=(), usb=()"
    );
    assert_eq!(
        boot.headers()["strict-transport-security"],
        "max-age=31536000"
    );
    let csp = boot.headers()["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("script-src 'self' 'wasm-unsafe-eval'"));
    assert!(csp.contains("base-uri 'none'"));
    assert!(csp.contains("frame-ancestors 'none'"));
    let boot_json = response_json(boot).await;
    assert_eq!(boot_json["mode"], "hosted");
    assert_eq!(boot_json["engine_revision"], ENGINE_REV);
    assert_eq!(boot_json["allow_direct_commits"], false);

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

#[tokio::test]
async fn hsts_omitted_on_http_and_when_disabled() {
    let assets = make_assets_dir();
    let stub = start_stub_github().await;
    let clock = TestClock::new(1_700_000_000);

    // Loopback HTTP never emits HSTS, but still sends X-Frame-Options and Permissions-Policy.
    let http_app = make_router(
        assets.path(),
        "http://127.0.0.1:8080",
        TEST_CLIENT_ID,
        TEST_KEY,
        &stub,
        clock.clone(),
        8,
    );
    let http_resp = http_app
        .oneshot(
            Request::builder()
                .uri("/api/bootstrap")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(http_resp.status(), StatusCode::OK);
    assert!(
        !http_resp
            .headers()
            .contains_key("strict-transport-security")
    );
    assert_eq!(http_resp.headers()["x-frame-options"], "DENY");
    assert_eq!(
        http_resp.headers()["permissions-policy"],
        "camera=(), microphone=(), geolocation=(), payment=(), usb=()"
    );

    // HTTPS with enable_hsts = false (TEFF_DISABLE_HSTS=true) omits HSTS.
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
        clock,
    )
    .unwrap();
    cfg.enable_hsts = false;
    let disabled_app = teff_server::build_router(teff_server::AppState::new(cfg).unwrap());
    let disabled_resp = disabled_app
        .oneshot(
            Request::builder()
                .uri("/api/bootstrap")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(disabled_resp.status(), StatusCode::OK);
    assert!(
        !disabled_resp
            .headers()
            .contains_key("strict-transport-security")
    );
    assert_eq!(disabled_resp.headers()["x-frame-options"], "DENY");

    // Boolean parser accepts standard truthy/falsy values and rejects garbage.
    use teff_server::config::parse_optional_bool_str;
    assert_eq!(
        parse_optional_bool_str("", "TEFF_DISABLE_HSTS").unwrap(),
        None
    );
    assert_eq!(
        parse_optional_bool_str("true", "TEFF_DISABLE_HSTS").unwrap(),
        Some(true)
    );
    assert_eq!(
        parse_optional_bool_str("1", "TEFF_DISABLE_HSTS").unwrap(),
        Some(true)
    );
    assert_eq!(
        parse_optional_bool_str("false", "TEFF_DISABLE_HSTS").unwrap(),
        Some(false)
    );
    assert_eq!(
        parse_optional_bool_str("0", "TEFF_DISABLE_HSTS").unwrap(),
        Some(false)
    );
    assert!(parse_optional_bool_str("maybe", "TEFF_DISABLE_HSTS").is_err());
}
