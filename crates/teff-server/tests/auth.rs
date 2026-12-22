mod common;

use axum::body::Body;
use axum::http::header::COOKIE;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use common::{
    TEST_CLIENT_ID, TEST_KEY, TEST_ORIGIN, TestClock, extract_cookie, extract_set_cookies,
    login_flow, make_assets_dir, make_router, response_json, start_stub_github,
};

#[tokio::test]
async fn stateless_restart_and_instance_separation() {
    let assets = make_assets_dir();
    let stub = start_stub_github().await;
    let clock = TestClock::new(1_700_000_000);

    let router1 = make_router(
        assets.path(),
        TEST_ORIGIN,
        TEST_CLIENT_ID,
        TEST_KEY,
        &stub,
        clock.clone(),
        8,
    );
    let (auth_cookie, csrf, user_id) = login_flow(
        &router1,
        TEST_ORIGIN,
        "__Host-teff_auth",
        "__Host-teff_oauth",
    )
    .await;
    assert_eq!(user_id, "4242");

    // Replace router with a fresh instance using the same keys.
    let router2 = make_router(
        assets.path(),
        TEST_ORIGIN,
        TEST_CLIENT_ID,
        TEST_KEY,
        &stub,
        clock.clone(),
        8,
    );
    let sess = router2
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/session")
                .header(COOKIE, &auth_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sess.status(), StatusCode::OK);
    let sess_json = response_json(sess).await;
    assert_eq!(sess_json["user"]["id"], "4242");
    assert_eq!(sess_json["user"]["actor"], "github:4242");
    assert_eq!(sess_json["csrf_token"], csrf);
    // Session must never return tokens or call GitHub /user.
    assert!(sess_json.get("access_token").is_none());
    assert!(sess_json.get("refresh_token").is_none());
    assert_eq!(stub.state.lock().unwrap().token_calls, 1);

    // Different origin / client ID must NOT accept cookie from instance 1.
    let other = make_router(
        assets.path(),
        "https://other.example.test",
        "Iv1.other",
        TEST_KEY,
        &stub,
        clock.clone(),
        8,
    );
    let other_sess = other
        .oneshot(
            Request::builder()
                .uri("/api/session")
                .header(COOKIE, &auth_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(response_json(other_sess).await["user"].is_null());

    // Key rotation invalidates cookie.
    let rotated = make_router(
        assets.path(),
        TEST_ORIGIN,
        TEST_CLIENT_ID,
        [0x99; 32],
        &stub,
        clock,
        8,
    );
    let rot_sess = rotated
        .oneshot(
            Request::builder()
                .uri("/api/session")
                .header(COOKIE, &auth_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(response_json(rot_sess).await["user"].is_null());
}

#[tokio::test]
async fn oauth_guards_mismatch_keeps_newer_cookie_and_rejects_return_to() {
    let assets = make_assets_dir();
    let stub = start_stub_github().await;
    let clock = TestClock::new(1_700_000_000);
    let app = make_router(
        assets.path(),
        TEST_ORIGIN,
        TEST_CLIENT_ID,
        TEST_KEY,
        &stub,
        clock.clone(),
        8,
    );

    // Reject return_to.
    let bad_start = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/start")
                .header("origin", TEST_ORIGIN)
                .header("x-teff-client", "browser")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"return_to":"/evil"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_start.status(), StatusCode::BAD_REQUEST);

    // Start valid OAuth.
    let start_resp = app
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
    let oauth_cookie = extract_cookie(&start_resp, "__Host-teff_oauth").unwrap();
    let set_cookies = extract_set_cookies(&start_resp);
    assert!(set_cookies[0].contains("HttpOnly"));
    assert!(set_cookies[0].contains("Secure"));
    assert!(set_cookies[0].contains("SameSite=Lax"));
    assert!(set_cookies[0].contains("Path=/"));
    assert!(!set_cookies[0].contains("Domain="));

    // Callback GET never exchanges tokens or mutates cookies.
    let cb = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/auth/github/callback?code=abc&state=xyz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cb.status(), StatusCode::OK);
    assert!(extract_set_cookies(&cb).is_empty());
    assert_eq!(stub.state.lock().unwrap().token_calls, 0);

    // Mismatched state fails and does NOT clear the newer OAuth cookie.
    let mismatch = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/complete")
                .header("origin", TEST_ORIGIN)
                .header("x-teff-client", "browser")
                .header("content-type", "application/json")
                .header(COOKIE, &oauth_cookie)
                .body(Body::from(r#"{"code":"c","state":"wrong"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mismatch.status(), StatusCode::UNAUTHORIZED);
    assert!(extract_set_cookies(&mismatch).is_empty());

    // Expired OAuth state fails.
    clock.advance(601);
    let start_json = response_json(start_resp).await;
    let url = reqwest::Url::parse(start_json["authorize_url"].as_str().unwrap()).unwrap();
    let state = url
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    let expired = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/complete")
                .header("origin", TEST_ORIGIN)
                .header("x-teff-client", "browser")
                .header("content-type", "application/json")
                .header(COOKIE, &oauth_cookie)
                .body(Body::from(
                    serde_json::json!({ "code": "c", "state": state }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(expired.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn refresh_preserves_csrf_and_session_expiry_logout_and_disconnect() {
    let assets = make_assets_dir();
    let stub = start_stub_github().await;
    let clock = TestClock::new(1_700_000_000);
    let app = make_router(
        assets.path(),
        TEST_ORIGIN,
        TEST_CLIENT_ID,
        TEST_KEY,
        &stub,
        clock.clone(),
        8,
    );

    let (auth_cookie, csrf, user_id) =
        login_flow(&app, TEST_ORIGIN, "__Host-teff_auth", "__Host-teff_oauth").await;

    let before_json = response_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/session")
                    .header(COOKIE, &auth_cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    let orig_session_exp = before_json["session_expires_at"].as_i64().unwrap();
    // S1-B: absolute session TTL shortened to 24 hours.
    assert_eq!(orig_session_exp, 1_700_000_000 + 24 * 60 * 60);

    // Advance 2 hours and refresh.
    clock.advance(7200);
    let refresh_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/refresh")
                .header("origin", TEST_ORIGIN)
                .header("x-csrf-token", &csrf)
                .header("x-teff-expected-user", &user_id)
                .header(COOKIE, &auth_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(refresh_resp.status(), StatusCode::OK);
    let new_cookie = extract_cookie(&refresh_resp, "__Host-teff_auth").unwrap();
    let after_json = response_json(refresh_resp).await;
    assert_eq!(after_json["csrf_token"], csrf);
    assert_eq!(
        after_json["session_expires_at"].as_i64().unwrap(),
        orig_session_exp
    );

    // Failed disconnect retains cookies and returns revocation_unconfirmed.
    stub.state.lock().unwrap().revoke_status = Some(StatusCode::BAD_GATEWAY);
    let fail_disc = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/disconnect")
                .header("origin", TEST_ORIGIN)
                .header("x-csrf-token", &csrf)
                .header("x-teff-expected-user", &user_id)
                .header("content-type", "application/json")
                .header(COOKIE, &new_cookie)
                .body(Body::from(r#"{"confirm_all_devices":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fail_disc.status(), StatusCode::BAD_GATEWAY);
    assert!(extract_set_cookies(&fail_disc).is_empty());
    assert_eq!(
        response_json(fail_disc).await["code"],
        "revocation_unconfirmed"
    );

    // Successful disconnect clears cookies.
    stub.state.lock().unwrap().revoke_status = Some(StatusCode::NO_CONTENT);
    let ok_disc = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/disconnect")
                .header("origin", TEST_ORIGIN)
                .header("x-csrf-token", &csrf)
                .header("x-teff-expected-user", &user_id)
                .header("content-type", "application/json")
                .header(COOKIE, &new_cookie)
                .body(Body::from(r#"{"confirm_all_devices":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_disc.status(), StatusCode::OK);
    let clears = extract_set_cookies(&ok_disc);
    assert!(clears.iter().any(|c| c.starts_with("__Host-teff_auth=;")));

    // Logout clears corrupt cookie without claiming GitHub revocation.
    let logout_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logout")
                .header("origin", TEST_ORIGIN)
                .header("x-teff-client", "browser")
                .header(COOKIE, "__Host-teff_auth=garbage")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(logout_resp.status(), StatusCode::OK);
    let logout_json = response_json(logout_resp).await;
    assert_eq!(logout_json["github_revoked"], false);
    assert_eq!(logout_json["access_token_revoked"], false);
    assert_eq!(stub.state.lock().unwrap().revoke_token_calls, 0);

    // Logout with valid session calls DELETE /applications/{client_id}/token best-effort.
    let ok_logout = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logout")
                .header("origin", TEST_ORIGIN)
                .header("x-teff-client", "browser")
                .header("x-csrf-token", &csrf)
                .header("x-teff-expected-user", &user_id)
                .header(COOKIE, &new_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_logout.status(), StatusCode::OK);
    let ok_logout_clears = extract_set_cookies(&ok_logout);
    assert!(
        ok_logout_clears
            .iter()
            .any(|c| c.starts_with("__Host-teff_auth=;"))
    );
    let ok_logout_json = response_json(ok_logout).await;
    assert_eq!(ok_logout_json["github_revoked"], false);
    assert_eq!(ok_logout_json["access_token_revoked"], true);
    assert_eq!(stub.state.lock().unwrap().revoke_token_calls, 1);

    // Even if upstream token revocation fails, logout still clears cookies.
    stub.state.lock().unwrap().revoke_token_status = Some(StatusCode::BAD_GATEWAY);
    let degraded_logout = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logout")
                .header("origin", TEST_ORIGIN)
                .header("x-teff-client", "browser")
                .header("x-csrf-token", &csrf)
                .header("x-teff-expected-user", &user_id)
                .header(COOKIE, &new_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(degraded_logout.status(), StatusCode::OK);
    assert!(
        extract_set_cookies(&degraded_logout)
            .iter()
            .any(|c| c.starts_with("__Host-teff_auth=;"))
    );
    let degraded_json = response_json(degraded_logout).await;
    assert_eq!(degraded_json["access_token_revoked"], false);
    assert_eq!(stub.state.lock().unwrap().revoke_token_calls, 2);
}

#[tokio::test]
async fn principal_csrf_and_origin_guards_block_requests() {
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
    let (auth_cookie, csrf, _user_id) =
        login_flow(&app, TEST_ORIGIN, "__Host-teff_auth", "__Host-teff_oauth").await;

    // Wrong expected user -> 409 session_changed.
    let wrong_user = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github")
                .header("origin", TEST_ORIGIN)
                .header("x-csrf-token", &csrf)
                .header("x-teff-expected-user", "9999")
                .header("content-type", "application/json")
                .header(COOKIE, &auth_cookie)
                .body(Body::from(r#"{"op":"installations"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wrong_user.status(), StatusCode::CONFLICT);
    assert_eq!(response_json(wrong_user).await["code"], "session_changed");

    // Wrong CSRF -> 403.
    let bad_csrf = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github")
                .header("origin", TEST_ORIGIN)
                .header("x-csrf-token", "wrong")
                .header("x-teff-expected-user", "4242")
                .header("content-type", "application/json")
                .header(COOKIE, &auth_cookie)
                .body(Body::from(r#"{"op":"installations"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_csrf.status(), StatusCode::FORBIDDEN);

    // Wrong Origin -> 403.
    let bad_origin = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github")
                .header("origin", "https://evil.example.test")
                .header("x-csrf-token", &csrf)
                .header("x-teff-expected-user", "4242")
                .header("content-type", "application/json")
                .header(COOKIE, &auth_cookie)
                .body(Body::from(r#"{"op":"installations"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_origin.status(), StatusCode::FORBIDDEN);
}
