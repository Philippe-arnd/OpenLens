//! Dashboard sign-in and login links. Moved out of main.rs as is (#307).

use super::*;

#[tokio::test]
async fn dashboard_requires_a_session_and_pages_are_locked_down() {
    let h = harness();
    let anon = get(&h, "/p/default", None, false).await;
    assert!(anon.status().is_redirection());
    let forged = get(
        &h,
        "/p/default",
        Some("ol_session=9999999999.deadbeef"),
        false,
    )
    .await;
    assert!(
        forged.status().is_redirection(),
        "forged cookie must not pass"
    );

    let cookie = login_cookie(&h).await;
    let page = get(&h, "/p/default", Some(&cookie), false).await;
    assert_eq!(page.status(), StatusCode::OK);
    let csp = page.headers()["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("default-src 'none'") && csp.contains("frame-ancestors 'none'"));
    assert_eq!(page.headers()["cross-origin-opener-policy"], "same-origin");
    assert_eq!(
        page.headers()["cross-origin-resource-policy"],
        "same-origin"
    );
    let policy = page.headers()["permissions-policy"].to_str().unwrap();
    assert!(policy.contains("camera=()") && policy.contains("geolocation=()"));
    // The SDK script stays loadable from another origin.
    let sdk = get(&h, "/c.js", None, false).await;
    assert!(sdk.headers().get("cross-origin-resource-policy").is_none());
    assert_eq!(sdk.headers()["access-control-allow-origin"], "*");
    let body = axum::body::to_bytes(page.into_body(), 1 << 20)
        .await
        .unwrap();
    let html = String::from_utf8_lossy(&body);
    assert!(
        html.contains("Waiting for the first events"),
        "empty project shows the onboarding state"
    );
    assert!(html.contains(&h.key), "and the capture key to wire the app");
}

#[tokio::test]
async fn wrong_token_login_fails() {
    let h = harness();
    let resp = router(h.state.clone())
        .oneshot(
            Request::post("/login")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("token=nope"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert!(resp.headers().get("set-cookie").is_none());
}

#[tokio::test]
async fn login_links_open_the_board_exactly_once() {
    let h = harness();
    let resp = router(h.state.clone())
        .oneshot(
            Request::post("/api/login-links")
                .header("authorization", "Bearer adm_test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(resp.into_body(), 1 << 20)
            .await
            .unwrap(),
    )
    .unwrap();
    let url = body["url"].as_str().unwrap();
    let path = &url[url.find("/l/").unwrap()..];
    // Link previews GET the link: that must not use it (#315).
    for _ in 0..2 {
        let page = get(&h, path, None, false).await;
        assert_eq!(page.status(), StatusCode::OK);
        assert!(page.headers().get("set-cookie").is_none());
    }
    let first = use_link(&h, path).await;
    assert!(first.status().is_redirection());
    assert!(first.headers().get("set-cookie").is_some());
    let second = use_link(&h, path).await;
    assert_eq!(second.status(), StatusCode::UNAUTHORIZED);
}

/// GHSA-cw55-f4wj-33cv (D-144): the first start's owner link goes to a file
/// only the server's user can read, not to the log, and the file goes once
/// the link is used.
#[tokio::test]
async fn the_owner_link_file_is_private_and_goes_once_used() {
    let h = harness();
    let t = h.state.meta.create_login_link_for(None, 3600).unwrap();
    let file =
        openlens_server::secrets::write_owner_link(&h.state.data_dir, &format!("/l/{t}")).unwrap();
    assert!(std::fs::read_to_string(&file).unwrap().contains(&t));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "group and others cannot read it");
    }
    let (status, session) = post_cookie(&h, &format!("/l/{t}"), "", "").await;
    assert!(status.is_redirection());
    assert!(session.is_some());
    assert!(!file.exists());
}

/// SEC-06: a public URL derived from request headers trusted a header any
/// client could send. `X-Forwarded-Host`/`-Proto` must only count from a
/// trusted proxy, and the public scheme must drive HSTS; `/api` responses
/// carry `nosniff` and `no-store`, since they are session-authenticated
/// JSON.
#[tokio::test]
async fn login_links_ignore_an_untrusted_forwarded_host() {
    let h = harness();

    async fn login_link(
        peer: &str,
        forwarded_host: &str,
        forwarded_proto: &str,
    ) -> (String, bool, bool, bool) {
        let h = harness();
        let mut req = Request::post("/api/login-links")
            .header("authorization", "Bearer adm_test")
            .header("host", "legit.example")
            .header("x-forwarded-host", forwarded_host)
            .header("x-forwarded-proto", forwarded_proto)
            .body(Body::empty())
            .unwrap();
        req.extensions_mut()
            .insert(axum::extract::ConnectInfo::<std::net::SocketAddr>(
                peer.parse().unwrap(),
            ));
        let resp = router(h.state.clone()).oneshot(req).await.unwrap();
        let hsts = resp.headers().get("strict-transport-security").is_some();
        let nosniff = resp
            .headers()
            .get("x-content-type-options")
            .is_some_and(|v| v == "nosniff");
        let no_store = resp
            .headers()
            .get("cache-control")
            .is_some_and(|v| v == "no-store");
        let body: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(resp.into_body(), 1 << 20)
                .await
                .unwrap(),
        )
        .unwrap();
        (
            body["url"].as_str().unwrap().to_owned(),
            hsts,
            nosniff,
            no_store,
        )
    }

    // A direct, public client cannot pick the host its own links use, and
    // its (forged) claim of HTTPS does not turn on HSTS.
    let (url, hsts, nosniff, no_store) =
        login_link("203.0.113.5:1234", "evil.example", "https").await;
    assert!(
        url.contains("legit.example") && !url.contains("evil.example"),
        "{url}"
    );
    assert!(!hsts, "an untrusted claim of HTTPS must not set HSTS");
    assert!(nosniff && no_store, "{url}");

    // Behind a trusted proxy (loopback/private, as the rest of the server
    // already treats X-Forwarded-For), the headers it sets are honoured.
    let (url, hsts, ..) = login_link("127.0.0.1:1234", "proxy.example", "https").await;
    assert!(url.contains("proxy.example"), "{url}");
    assert!(hsts, "a trusted proxy's https must set HSTS");

    // The session cookie itself follows the same public scheme (SEC-06):
    // `__Host-` over HTTPS, plain otherwise.
    let secure = router(h.state.clone())
        .oneshot({
            let mut req = Request::post("/login")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-forwarded-proto", "https")
                .body(Body::from("token=adm_test"))
                .unwrap();
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo::<std::net::SocketAddr>(
                    "127.0.0.1:1234".parse().unwrap(),
                ));
            req
        })
        .await
        .unwrap();
    let cookie = secure.headers()["set-cookie"].to_str().unwrap();
    assert!(
        cookie.starts_with("__Host-ol_session=") && cookie.contains("; Secure"),
        "{cookie}"
    );
}

/// A form POST that also returns the session cookie it sets, if any.
async fn post_cookie(
    h: &Harness,
    uri: &str,
    cookie: &str,
    body: &str,
) -> (StatusCode, Option<String>) {
    let r = router(h.state.clone())
        .oneshot(
            Request::post(uri)
                .header("cookie", cookie)
                .header("origin", "http://localhost:8686")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let set = r
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("ol_session="))
        .map(|v| v.split(';').next().unwrap().to_owned());
    (r.status(), set)
}

#[tokio::test]
async fn the_token_holder_creates_an_account_then_signs_in_with_a_password() {
    let h = harness();
    let token = login_cookie(&h).await;
    // Weak or mistyped: refused.
    let (s, page) = post_form_body(
        &h,
        "/me/password",
        &token,
        "email=ann%40example.com&password=short&again=short",
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(page.contains("at least 12"), "{page}");
    // The owner becomes a real admin account.
    let (s, first) = post_cookie(
        &h,
        "/me/password",
        &token,
        "email=ann%40example.com&password=violet+tram+seven&again=violet+tram+seven",
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let first = first.expect("signed in as the account");
    let ann = h.state.meta.users().unwrap().remove(0).id;
    assert!(first.contains(&format!(".{ann}.")), "{first}");
    // The login page now leads with the password, the token folded below.
    let page = body_text(get(&h, "/login", None, false).await).await;
    assert!(page.contains("action=\"/login/password\"") && page.contains("Use the admin token"));
    // Wrong password and unknown email: the same answer.
    let (s1, _) = post_cookie(
        &h,
        "/login/password",
        "",
        "email=ann%40example.com&password=nope+nope+nope",
    )
    .await;
    let (s2, _) = post_cookie(
        &h,
        "/login/password",
        "",
        "email=bob%40example.com&password=nope+nope+nope",
    )
    .await;
    assert_eq!(
        (s1, s2),
        (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED)
    );
    // The right one.
    let (s, session) = post_cookie(
        &h,
        "/login/password",
        "",
        "email=ann%40example.com&password=violet+tram+seven",
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let session = session.unwrap();
    assert_eq!(
        get(&h, "/me", Some(&session), false).await.status(),
        StatusCode::OK
    );
    // Changing it needs the current one, and signs out the older sessions.
    let (s, _) = post_form_body(
        &h,
        "/me/password",
        &session,
        "current=wrong&password=amber+kite+river&again=amber+kite+river",
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let (s, fresh) = post_cookie(
        &h,
        "/me/password",
        &session,
        "current=violet+tram+seven&password=amber+kite+river&again=amber+kite+river",
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let fresh = fresh.unwrap();
    assert_ne!(
        get(&h, "/me", Some(&first), false).await.status(),
        StatusCode::OK,
        "older session out"
    );
    assert_eq!(
        get(&h, "/me", Some(&fresh), false).await.status(),
        StatusCode::OK
    );
    let (s, _) = post_cookie(
        &h,
        "/login/password",
        "",
        "email=ann%40example.com&password=violet+tram+seven",
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "old password");
    // The token always works: the way back in.
    assert!(login_cookie(&h).await.starts_with("ol_session="));
}

#[tokio::test]
async fn an_admin_resets_a_password_with_a_one_time_link() {
    let h = harness();
    let token = login_cookie(&h).await;
    // An invited viewer signs in with their link and sets a password.
    let vic = h
        .state
        .meta
        .upsert_user("vic@example.com", "viewer", None)
        .unwrap();
    let t = h
        .state
        .meta
        .create_login_link_for(Some(&vic.id), 3600)
        .unwrap();
    let (_, link_session) = post_cookie(&h, &format!("/l/{t}"), "", "").await;
    let link_session = link_session.expect("signed in by the link");
    let (s, _) = post_cookie(
        &h,
        "/me/password",
        &link_session,
        "password=violet+tram+seven&again=violet+tram+seven",
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER, "a viewer sets a password");
    let (s, session) = post_cookie(
        &h,
        "/login/password",
        "",
        "email=vic%40example.com&password=violet+tram+seven",
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let session = session.unwrap();
    // The token holder can't take over that email as their own account.
    let (s, page) = post_form_body(
        &h,
        "/me/password",
        &token,
        "email=vic%40example.com&password=amber+kite+river&again=amber+kite+river",
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(page.contains("already belongs"), "{page}");
    assert_eq!(h.state.meta.user(&vic.id).unwrap().unwrap().role, "viewer");
    // The admin resets it: a one-time link, the old password and sessions out.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let (s, page) =
        post_form_body(&h, &format!("/users/{}/reset-password", vic.id), &token, "").await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let link = page
        .split("/l/")
        .nth(1)
        .and_then(|r| r.split('<').next())
        .expect("a link on the page")
        .to_owned();
    assert!(!page.contains("violet tram"), "no password shown");
    assert_ne!(
        get(&h, "/me", Some(&session), false).await.status(),
        StatusCode::OK,
        "sessions end"
    );
    let (s, _) = post_cookie(
        &h,
        "/login/password",
        "",
        "email=vic%40example.com&password=violet+tram+seven",
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "old password gone");
    let (_, fresh) = post_cookie(&h, &format!("/l/{link}"), "", "").await;
    let fresh = fresh.expect("the reset link signs in once");
    let (s, _) = post_cookie(
        &h,
        "/me/password",
        &fresh,
        "password=amber+kite+river&again=amber+kite+river",
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER, "a new one, no current needed");
    let (s, _) = post_cookie(&h, &format!("/l/{link}"), "", "").await;
    assert_ne!(s, StatusCode::SEE_OTHER, "the link works once");
}

#[tokio::test]
async fn wrong_current_passwords_are_slowed_down_and_audited() {
    let h = harness();
    let u = h
        .state
        .meta
        .upsert_user("cur@example.com", "viewer", None)
        .unwrap();
    let t = h
        .state
        .meta
        .create_login_link_for(Some(&u.id), 3600)
        .unwrap();
    let (_, s0) = post_cookie(&h, &format!("/l/{t}"), "", "").await;
    let s0 = s0.unwrap();
    let (s, _) = post_cookie(
        &h,
        "/me/password",
        &s0,
        "password=violet+tram+seven&again=violet+tram+seven",
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let (_, s1) = post_cookie(
        &h,
        "/login/password",
        "",
        "email=cur%40example.com&password=violet+tram+seven",
    )
    .await;
    let s1 = s1.unwrap();
    let start = std::time::Instant::now();
    for _ in 0..4 {
        let (s, _) = post_form_body(
            &h,
            "/me/password",
            &s1,
            "current=nope&password=amber+kite+river&again=amber+kite+river",
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    assert!(
        start.elapsed() >= std::time::Duration::from_secs(1),
        "the 4th try waited"
    );
    let audit = h.state.meta.audit_log(50).unwrap();
    let n = audit
        .iter()
        .filter(|e| e.3 == "auth.password_failed")
        .count();
    assert!(n >= 4, "{n} failures audited");
}

/// Without an email the link is the owner's: a role or a project list
/// with none is refused, not left out.
#[tokio::test]
async fn a_login_link_for_nobody_takes_no_role_and_no_projects() {
    let h = harness();
    for (body, status) in [
        (
            r#"{"role":"viewer","projects":["default"]}"#,
            StatusCode::BAD_REQUEST,
        ),
        (r#"{"role":"viewer"}"#, StatusCode::BAD_REQUEST),
        (
            r#"{"email":null,"projects":["default"]}"#,
            StatusCode::BAD_REQUEST,
        ),
        ("{}", StatusCode::OK),
    ] {
        let resp = router(h.state.clone())
            .oneshot(
                Request::post("/api/login-links")
                    .header("authorization", "Bearer adm_test")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), status, "{body}");
    }
}

/// A new link for someone who already has an account keeps their access:
/// a role or project list left out is not reset to the defaults.
#[tokio::test]
async fn a_new_login_link_keeps_the_access_a_user_has() {
    let h = harness();
    let link = |body: serde_json::Value| {
        let st = h.state.clone();
        async move {
            let resp = router(st)
                .oneshot(
                    Request::post("/api/login-links")
                        .header("authorization", "Bearer adm_test")
                        .header("content-type", "application/json")
                        .body(if body.is_null() {
                            Body::empty()
                        } else {
                            Body::from(body.to_string())
                        })
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            let v: serde_json::Value = serde_json::from_slice(
                &axum::body::to_bytes(resp.into_body(), 1 << 20)
                    .await
                    .unwrap(),
            )
            .unwrap();
            v
        }
    };
    link(serde_json::json!({"email": "v@example.com", "role": "viewer", "projects": ["default"]}))
        .await;
    let again = link(serde_json::json!({"email": "v@example.com"})).await;
    assert_eq!(
        again["user"]["projects"],
        serde_json::json!(["default"]),
        "scope kept"
    );
    link(serde_json::json!({"email": "a@example.com", "role": "admin"})).await;
    let again = link(serde_json::json!({"email": "a@example.com"})).await;
    assert_eq!(again["user"]["role"], "admin", "role kept");
    // Another admin, so this one may be made a viewer.
    link(serde_json::json!({"email": format!("boss{}example.com", '\u{40}'), "role": "admin"}))
        .await;
    let changed = link(serde_json::json!({"email": "a@example.com", "role": "viewer"})).await;
    assert_eq!(
        changed["user"]["role"], "viewer",
        "an explicit role still applies"
    );
    let owner = link(serde_json::Value::Null).await;
    assert!(
        owner["expires_in_days"].as_u64() < again["expires_in_days"].as_u64(),
        "an owner link says it lasts less than an invite"
    );
}

/// First setup: the owner lands on the welcome page, creates their admin
/// account and continues as that user; once someone has an account, the
/// token goes straight to the board.
#[tokio::test]
async fn first_owner_login_creates_the_admin_account() {
    let h = harness();
    let login = || async {
        router(h.state.clone())
            .oneshot(
                Request::post("/login")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from("token=adm_test"))
                    .unwrap(),
            )
            .await
            .unwrap()
    };
    let first = login().await;
    assert_eq!(first.headers()["location"], "/welcome");
    let owner = first.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    assert_eq!(
        get(&h, "/welcome", Some(&owner), false).await.status(),
        StatusCode::OK
    );
    assert!(
        get(&h, "/welcome", None, false)
            .await
            .status()
            .is_redirection()
    );

    let welcome = |body: &'static str| {
        let owner = owner.clone();
        let state = h.state.clone();
        async move {
            router(state)
                .oneshot(
                    Request::post("/welcome")
                        .header("cookie", &owner)
                        .header("origin", "http://localhost:8686")
                        .header("content-type", "application/x-www-form-urlencoded")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap()
        }
    };
    // Password sign-in is on: the account gets its password here (#775).
    assert_eq!(
        welcome("email=Phil%40Example.com").await.status(),
        StatusCode::BAD_REQUEST
    );
    let mismatch =
        welcome("email=Phil%40Example.com&password=violet+tram+seven&again=violet+tram+eight")
            .await;
    assert_eq!(mismatch.status(), StatusCode::BAD_REQUEST);
    // The error is tied to the repeat field, and the summary links it (#683);
    // the email typed comes back, the passwords do not.
    let page = body_text(mismatch).await;
    assert!(page.contains("error-summary") && page.contains("href=\"#again\""));
    assert!(page.contains("aria-describedby=\"again-error\""));
    assert!(page.contains("value=\"Phil"), "the email typed is kept");
    assert!(!page.contains("violet tram"));
    assert!(h.state.meta.users().unwrap().is_empty());
    let created =
        welcome("email=Phil%40Example.com&password=violet+tram+seven&again=violet+tram+seven")
            .await;
    assert_eq!(created.status(), StatusCode::OK);
    let user = created.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    assert_ne!(user, owner, "the session now belongs to the new account");
    let users = h.state.meta.users().unwrap();
    assert_eq!(users.len(), 1);
    // #799: the agent's token is made with the account, belongs to it, and
    // is shown once in the block to paste.
    let page = body_text(created).await;
    assert!(page.contains("Bearer olt_") && page.contains("Wire an app to OpenLens at"));
    let tokens = h.state.meta.api_tokens().unwrap();
    assert_eq!(tokens.len(), 1);
    assert_eq!(
        (
            tokens[0].scope.as_str(),
            tokens[0].projects.is_none(),
            tokens[0].label.as_str(),
            tokens[0].owner.as_deref()
        ),
        ("write", true, "coding agent", Some(users[0].id.as_str()))
    );
    assert_eq!(
        (users[0].email.as_str(), users[0].role.as_str()),
        ("phil@example.com", "admin")
    );
    assert_eq!(
        get(&h, "/users", Some(&user), false).await.status(),
        StatusCode::OK
    );
    assert!(
        get(&h, "/welcome", Some(&user), false)
            .await
            .status()
            .is_redirection(),
        "a user already has an account"
    );

    assert_eq!(
        login().await.headers()["location"],
        "/",
        "set up: straight to the board"
    );
    // The password works without the token, and the creation is audited.
    let back = router(h.state.clone())
        .oneshot(
            Request::post("/login/password")
                .header("origin", "http://localhost:8686")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "email=phil%40example.com&password=violet+tram+seven",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(back.status(), StatusCode::SEE_OTHER);
    let log = body_text(get(&h, "/api/audit", None, true).await).await;
    assert!(
        log.contains("auth.password_set") && log.contains("account created"),
        "{log}"
    );

    // Once someone has an account, the welcome page is closed even to the
    // token: it can never promote a member (#775).
    h.state
        .meta
        .upsert_user("vi@example.com", "viewer", None)
        .unwrap();
    assert!(
        get(&h, "/welcome", Some(&owner), false)
            .await
            .status()
            .is_redirection()
    );
    let r =
        welcome("email=vi%40example.com&password=violet+tram+seven&again=violet+tram+seven").await;
    assert!(r.status().is_redirection());
    assert_eq!(
        h.state
            .meta
            .user_by_email("vi@example.com")
            .unwrap()
            .unwrap()
            .role,
        "viewer"
    );
}

/// One request from a client address (as a trusted proxy reports it).
async fn from(h: &Harness, ip: &str, req: axum::http::request::Builder, body: &str) -> StatusCode {
    router(h.state.clone())
        .oneshot(
            req.header("x-forwarded-for", ip)
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

async fn bearer_from(h: &Harness, ip: &str, token: &str) -> StatusCode {
    let req = Request::get("/api/projects").header("authorization", format!("Bearer {token}"));
    from(h, ip, req, "").await
}

async fn login_from(h: &Harness, ip: &str, token: &str) -> StatusCode {
    let req = Request::post("/login").header("content-type", "application/x-www-form-urlencoded");
    from(h, ip, req, &format!("token={token}")).await
}

#[tokio::test]
async fn wrong_admin_tokens_use_up_the_address_failure_budget() {
    let h = harness();
    // Wrong bearer tokens from one address: refused once its budget is used.
    let a = "198.51.100.40";
    let mut fails = 0;
    while bearer_from(&h, a, "wrong-token").await != StatusCode::TOO_MANY_REQUESTS {
        fails += 1;
        assert!(fails < 1000, "wrong bearer tokens are never limited");
    }
    assert_eq!(
        bearer_from(&h, a, "adm_test").await,
        StatusCode::TOO_MANY_REQUESTS,
        "not even the right token from there"
    );
    assert_eq!(
        bearer_from(&h, "198.51.100.41", "adm_test").await,
        StatusCode::OK
    );
    // Another address, one failure short; a wrong admin token on the login
    // page counts too, and is audited.
    let b = "198.51.100.42";
    for _ in 1..fails {
        assert_eq!(
            bearer_from(&h, b, "wrong-token").await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(login_from(&h, b, "nope").await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        bearer_from(&h, b, "adm_test").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        login_from(&h, b, "adm_test").await,
        StatusCode::UNAUTHORIZED,
        "the login page refuses that address too"
    );
    let audit = h.state.meta.audit_log(50).unwrap();
    assert!(audit.iter().any(|e| e.3 == "auth.admin_token_failed"));
}

#[tokio::test]
async fn wrong_tokens_on_the_pages_and_mcp_use_up_the_same_budget() {
    let h = harness();
    let ask = |ip: &'static str, uri: &'static str, token: &'static str| {
        let req = if uri == "/mcp" {
            Request::post(uri)
        } else {
            Request::get(uri)
        };
        let req = req.header("authorization", format!("Bearer {token}"));
        let h = &h;
        async move {
            from(
                h,
                ip,
                req,
                "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}",
            )
            .await
        }
    };
    for (ip, uri, wrong) in [
        ("198.51.100.50", "/p/default", "wrong-token"),
        ("198.51.100.51", "/users", "wrong-token"),
        ("198.51.100.52", "/mcp", "wrong-token"),
        ("198.51.100.53", "/mcp", "olt_wrong"),
    ] {
        let mut fails = 0;
        while ask(ip, uri, wrong).await != StatusCode::TOO_MANY_REQUESTS {
            fails += 1;
            assert!(fails < 1000, "wrong tokens on {uri} are never limited");
        }
        assert_eq!(
            bearer_from(&h, ip, "adm_test").await,
            StatusCode::TOO_MANY_REQUESTS,
            "one budget with the API: {uri}"
        );
    }
    // The right token on a page costs nothing.
    let ip = "198.51.100.54";
    for _ in 0..40 {
        assert_eq!(ask(ip, "/users", "adm_test").await, StatusCode::OK);
    }
}

#[tokio::test]
async fn a_refused_password_attempt_is_not_audited() {
    let h = harness();
    let ip = "198.51.100.60";
    while bearer_from(&h, ip, "wrong-token").await != StatusCode::TOO_MANY_REQUESTS {}
    let req = Request::post("/login/password")
        .header("content-type", "application/x-www-form-urlencoded");
    let status = from(&h, ip, req, "email=x%40example.com&password=nope").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let audit = h.state.meta.audit_log(50).unwrap();
    assert!(!audit.iter().any(|e| e.3 == "auth.password_failed"));
}
