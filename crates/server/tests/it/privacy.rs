//! Forgetting, share links, forms and the timeline. Moved out of main.rs as is (#307).

use super::*;

/// An id such as `tenant/42` is one segment of the address, encoded: its
/// links open its page, its export and its deletion.
#[tokio::test]
async fn a_person_whose_id_has_a_slash_is_opened_exported_and_forgotten() {
    let h = harness();
    let body = serde_json::json!({
        "key": h.key,
        "batch": [
            {"event": "$identify", "distinct_id": "tenant/42", "properties": {"$role": "admin"}},
            {"event": "note_saved", "distinct_id": "tenant/42"}
        ]
    })
    .to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let page = "/p/default/people/tenant%2F42";
    let events = body_text(get(&h, "/p/default/events", Some(&owner), false).await).await;
    assert!(events.contains(&format!("href=\"{page}\"")), "{events}");
    let r = get(&h, page, Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::OK);
    let html = body_text(r).await;
    let export = format!("{page}/export.json");
    assert!(
        html.contains("tenant/42") && html.contains(&format!("href=\"{export}\"")),
        "{html}"
    );
    let export = body_text(get(&h, &export, Some(&owner), false).await).await;
    assert!(export.contains("note_saved"), "{export}");
    assert_eq!(
        post_form(&h, &format!("{page}/forget"), &owner, "confirm=tenant%2F42").await,
        StatusCode::OK
    );
    let left = "SELECT count(*) AS n FROM raw_events WHERE distinct_id = 'tenant/42'";
    let left = h.state.query.sql("default", left).await.unwrap();
    assert_eq!(left.rows[0]["n"].as_i64(), Some(0));
}

#[tokio::test]
async fn a_forgotten_person_is_gone_everywhere_and_stays_gone() {
    let h = harness();
    let body = serde_json::json!({
        "key": h.key,
        "batch": [
            {"event": "$pageview", "distinct_id": "anon-1", "properties": {"$pathname": "/"}},
            {"event": "$identify", "distinct_id": "ana", "properties": {"$anon_distinct_id": "anon-1", "$role": "admin"}},
            {"event": "note_saved", "distinct_id": "ana"},
            {"event": "note_saved", "distinct_id": "bo"}
        ]
    })
    .to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let export =
        body_text(get(&h, "/p/default/people/ana/export.json", Some(&owner), false).await).await;
    assert!(
        export.contains("note_saved") && export.contains("anon-1"),
        "{export}"
    );
    assert_eq!(
        post_form(&h, "/p/default/people/ana/forget", &owner, "confirm=bo").await,
        StatusCode::BAD_REQUEST
    );
    // The identity recorded at capture (#450) holds the link until erasure.
    assert_eq!(
        h.state.meta.aliases_of("default", "ana").unwrap(),
        vec!["anon-1".to_owned()]
    );
    assert_eq!(
        post_form(&h, "/p/default/people/ana/forget", &owner, "confirm=ana").await,
        StatusCode::OK
    );
    let n = |sql: &'static str| {
        let q = h.state.query.clone();
        async move {
            q.sql("default", sql).await.unwrap().rows[0]["n"]
                .as_i64()
                .unwrap()
        }
    };
    assert_eq!(
        n("SELECT count(*) AS n FROM raw_events WHERE distinct_id IN ('ana', 'anon-1')").await,
        0
    );
    assert_eq!(
        n("SELECT count(*) AS n FROM raw_events WHERE distinct_id = 'bo'").await,
        1,
        "others untouched"
    );
    assert!(h.state.meta.person("default", "ana").unwrap().is_none());
    assert!(
        h.state
            .meta
            .aliases_of("default", "ana")
            .unwrap()
            .is_empty()
    );
    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();
    let kept = h.state.meta.identities("default").unwrap().unwrap();
    assert!(
        kept.persons.iter().all(|p| p.person != "ana")
            && kept
                .aliases
                .iter()
                .all(|(a, p)| a != "anon-1" && p != "ana"),
        "{kept:?}"
    );
    // Anything they send later is dropped.
    let again =
        serde_json::json!({"key": h.key, "batch": [{"event": "note_saved", "distinct_id": "ana"}]})
            .to_string();
    post(&h, "/capture", again.into_bytes(), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    assert_eq!(
        n("SELECT count(*) AS n FROM raw_events WHERE distinct_id = 'ana'").await,
        0
    );
    // The audit log has the export and the erasure; viewers can't see it.
    let log = body_text(get(&h, "/audit", Some(&owner), false).await).await;
    assert!(log.contains("person.forget") && log.contains("person.export"));
    let viewer = invite(
        &h,
        serde_json::json!({"email": "v@example.com", "role": "viewer"}),
    )
    .await;
    assert_eq!(
        get(&h, "/audit", Some(&viewer), false).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post_form(&h, "/p/default/people/bo/forget", &viewer, "confirm=bo").await,
        StatusCode::FORBIDDEN
    );
    let api = body_text(get(&h, "/api/audit", None, true).await).await;
    assert!(api.contains("user.invite"));
}

/// D-266: a shared page is kept for some minutes, never past an erasure.
#[tokio::test]
async fn a_shared_page_counts_a_forgotten_person_no_more() {
    let h = harness();
    let body = serde_json::json!({"key": h.key, "batch": [
        {"event": "$identify", "distinct_id": "ana"},
        {"event": "note_saved", "distinct_id": "ana"},
        {"event": "$identify", "distinct_id": "bo"},
        {"event": "note_saved", "distinct_id": "bo"}
    ]});
    let (s, _) = post(&h, "/capture", body.to_string().into_bytes(), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let link = unread::board_link(&h).await;
    let view = async || body_text(get(&h, &link, None, false).await).await;
    let before = view().await;
    assert!(before.contains("of 2 known"), "{before}");
    let owner = login_cookie(&h).await;
    assert_eq!(
        post_form(&h, "/p/default/people/ana/forget", &owner, "confirm=ana").await,
        StatusCode::OK
    );
    let after = view().await;
    assert!(after.contains("of 1 known"), "{after}");
}

/// A share link expires after 30 days unless the form asks otherwise;
/// `days=0` is an explicit "never", listed as such (#672, D-124).
#[tokio::test]
async fn share_links_expire_after_30_days_unless_never_is_chosen() {
    let h = harness();
    let owner = login_cookie(&h).await;
    for form in ["scope=board", "scope=digest&days=0"] {
        let (s, _) = post_form_body(&h, "/p/default/settings/share", &owner, form).await;
        assert_eq!(s, StatusCode::OK, "{form}");
    }
    let links = h.state.meta.share_links("default").unwrap();
    let by = |scope: &str| links.iter().find(|l| l.scope == scope).unwrap();
    let left = by("board").expires_at.unwrap() - chrono::Utc::now().timestamp();
    assert!((29 * 86400..=30 * 86400).contains(&left), "{left}");
    assert_eq!(by("digest").expires_at, None, "days=0 is never");
    let page = body_text(get(&h, "/p/default/settings/sharing", Some(&owner), false).await).await;
    assert!(page.contains("No end date"), "the list says so");
}

#[tokio::test]
async fn share_links_open_without_login_and_stop_when_revoked() {
    let h = harness();
    let (status, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let (s, page) = post_form_body(
        &h,
        "/p/default/settings/share",
        &owner,
        "scope=board&days=30&embed=https%3A%2F%2Fintranet.example.com",
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let token = page
        .split("/s/")
        .nth(1)
        .unwrap()
        .split([' ', '<', '&', '"'])
        .next()
        .unwrap()
        .to_owned();
    let view = get(&h, &format!("/s/{token}"), None, false).await;
    assert_eq!(view.status(), StatusCode::OK);
    let csp = view.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        csp.contains("frame-ancestors https://intranet.example.com"),
        "{csp}"
    );
    let html = body_text(view).await;
    assert!(html.contains("Read-only view") && html.contains("<h1>Home</h1>"));
    assert!(
        !html.contains("action=\"/p/") && !html.contains("/watch?") && !html.contains(" style=")
    );
    assert_eq!(
        get(&h, "/s/sh_nope", None, false).await.status(),
        StatusCode::NOT_FOUND
    );
    let (s, refused) = post_form_body(
        &h,
        "/p/default/settings/share",
        &owner,
        "scope=digest&embed=http%3A%2F%2Fevil.example",
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "http origins refused");
    // The Sharing tab, its dialog open with what was typed (#1028 B6).
    let at = refused.find(r#"id="share-new" popover open"#).unwrap();
    let dialog = &refused[at..at + refused[at..].find("</dialog>").unwrap()];
    assert!(
        dialog.contains(r#"value="http://evil.example""#),
        "{dialog}"
    );
    assert!(dialog.contains(r#"aria-invalid="true""#), "{dialog}");
    assert!(dialog.contains(r#"value="digest" checked"#), "{dialog}");
    let viewer = invite(
        &h,
        serde_json::json!({"email": "v@example.com", "role": "viewer"}),
    )
    .await;
    assert_eq!(
        post_form(&h, "/p/default/settings/share", &viewer, "scope=board").await,
        StatusCode::FORBIDDEN
    );
    let id = h.state.meta.share_links("default").unwrap()[0].id.clone();
    // Revoking is confirmed in its dialog (#681): a bare POST revokes
    // nothing.
    let revoke = format!("/p/default/settings/share/{id}/revoke");
    assert_eq!(
        post_form(&h, &revoke, &owner, "").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(&h, &format!("/s/{token}"), None, false).await.status(),
        StatusCode::OK
    );
    let html = body_text(
        get(
            &h,
            &format!("/p/default/settings/sharing?confirm=revoke&item={id}"),
            Some(&owner),
            false,
        )
        .await,
    )
    .await;
    assert!(html.contains("class=\"shell\" inert"), "{html}");
    assert!(html.contains(&format!("action=\"{revoke}\"")), "{html}");
    assert_eq!(
        post_form(&h, &revoke, &owner, "confirm=revoke").await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        get(&h, &format!("/s/{token}"), None, false).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn forms_show_the_field_where_people_give_up() {
    let h = harness();
    let mut batch = Vec::new();
    let t0 = chrono::Utc::now() - chrono::Duration::minutes(30);
    let mut k = 0;
    let mut at = || {
        k += 1;
        (t0 + chrono::Duration::seconds(k)).to_rfc3339()
    };
    for (s, fields, sent) in [
        ("s1", vec!["email", "phone"], false),
        ("s2", vec!["email", "phone"], false),
        ("s3", vec!["email"], true),
    ] {
        for f in fields {
            batch.push(serde_json::json!({"event": "$field", "distinct_id": s, "session_id": s, "timestamp": at(), "properties": {"$pathname": "/signup", "$form": "signup", "$field": f, "$ms": 1500, "$changed": true}}));
        }
        if sent {
            batch.push(serde_json::json!({"event": "$submit", "distinct_id": s, "session_id": s, "timestamp": at(), "properties": {"$pathname": "/signup", "$form": "signup"}}));
        }
    }
    let body = serde_json::json!({"key": h.key, "batch": batch}).to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/forms", Some(&owner), false).await).await;
    assert!(
        page.contains("signup")
            && page.contains("67%</strong> abandoned")
            && !page.contains(" style="),
        "{page}"
    );
    let phone = page.find(">phone<").unwrap();
    let email = page.find(">email<").unwrap();
    assert!(phone < email, "phone, where people leave, comes first");
}

#[tokio::test]
async fn the_timeline_gathers_changes_and_notes() {
    let h = harness();
    let (status, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let viewer = invite(
        &h,
        serde_json::json!({"email": "v@example.com", "role": "viewer"}),
    )
    .await;
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    // Anyone signed in adds a note; flag changes come from the audit log.
    assert_eq!(
        post_form(
            &h,
            "/p/default/timeline",
            &viewer,
            &format!("day={today}&body=Pricing+page+shipped")
        )
        .await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        post_form(
            &h,
            "/p/default/flags-edit",
            &owner,
            "key=beta&rollout=10&enabled=on"
        )
        .await,
        StatusCode::SEE_OTHER
    );
    let page = body_text(get(&h, "/p/default/timeline", Some(&owner), false).await).await;
    assert!(
        page.contains("Pricing page shipped")
            && page.contains("Flag beta changed")
            && !page.contains(" style=")
    );
    let api = body_text(
        router(h.state.clone())
            .oneshot(
                Request::post("/api/projects/default/timeline")
                    .header("authorization", "Bearer adm_test")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"body":"Deployed v2"}"#))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(api.contains("\"id\""), "{api}");
    let list = body_text(get(&h, "/api/projects/default/timeline", None, true).await).await;
    assert!(list.contains("Deployed v2") && list.contains("Pricing page shipped"));
    let board = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
    assert!(
        board.contains("class=\"marker ") && board.contains("Pricing page shipped"),
        "today's change is marked under the active people chart"
    );
    // A viewer can't delete the owner's note… but can delete their own.
    let notes = h.state.meta.notes("default", "2000-01-01").unwrap();
    let api_note = notes.iter().find(|n| n.4 == "Deployed v2").unwrap().0;
    let own = notes
        .iter()
        .find(|n| n.4 == "Pricing page shipped")
        .unwrap()
        .0;
    assert_eq!(
        post_form(
            &h,
            &format!("/p/default/timeline/{api_note}/delete"),
            &viewer,
            "confirm=delete"
        )
        .await,
        StatusCode::FORBIDDEN
    );
    // Deleting is confirmed in its dialog (#681): a bare POST deletes
    // nothing, and the dialog is only offered on the viewer's own note.
    let own_delete = format!("/p/default/timeline/{own}/delete");
    assert_eq!(
        post_form(&h, &own_delete, &viewer, "").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.state.meta.notes("default", "2000-01-01").unwrap().len(),
        notes.len()
    );
    let page = |id: i64| format!("/p/default/timeline?confirm=delete&item={id}");
    let html = body_text(get(&h, &page(own), Some(&viewer), false).await).await;
    assert!(html.contains("class=\"shell\" inert"), "{html}");
    assert!(html.contains(&format!("action=\"{own_delete}\"")), "{html}");
    let html = body_text(get(&h, &page(api_note), Some(&viewer), false).await).await;
    // The page's own *Add a note* dialog (#1028 B2) is not a confirmation.
    assert!(
        !html.contains("<dialog class=\"dialog\""),
        "not theirs to delete"
    );
    assert_eq!(
        post_form(&h, &own_delete, &viewer, "confirm=delete").await,
        StatusCode::SEE_OTHER
    );
}

/// The confirmation dialogs (#545): `?confirm=<action>` opens one on the
/// page, holding the form that posts what it always did; an unknown action
/// opens none; and the destructive POSTs still refuse a missing
/// confirmation.
#[tokio::test]
async fn confirm_dialogs_post_the_same_forms_and_an_empty_confirmation_is_refused() {
    let h = harness();
    let body = serde_json::json!({
        "key": h.key,
        "batch": [{"event": "note_saved", "distinct_id": "ana"}]
    })
    .to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    assert_eq!(
        post_form(&h, "/p/default/flags-edit", &owner, "key=editor&rollout=10").await,
        StatusCode::SEE_OTHER
    );
    for (uri, action) in [
        (
            "/p/default/people/ana?confirm=forget",
            "/p/default/people/ana/forget",
        ),
        (
            "/p/default/flags-edit?key=editor&confirm=delete",
            "/p/default/flags/editor/delete",
        ),
        (
            "/p/default/settings/data?confirm=delete",
            "/p/default/settings/delete",
        ),
        (
            "/p/default/settings/data?confirm=erase-data",
            "/p/default/settings/erase-data",
        ),
    ] {
        let html = body_text(get(&h, uri, Some(&owner), false).await).await;
        assert_eq!(html.matches("<dialog").count(), 1, "{uri}");
        let dialog = &html[html.find("<dialog").unwrap()..html.find("</dialog>").unwrap()];
        assert!(
            dialog.contains(&format!("action=\"{action}\"")),
            "{uri}: {dialog}"
        );
        assert!(dialog.contains("name=\"confirm\""), "{uri}");
        // No script but the browser-zone one every dashboard page loads (#858)
        // and the first-party enhancements: the palette (#1028 B3), filters, toasts (B4).
        let rest = html
            .replace(openlens_ui::tz_tag(), "")
            .replace(openlens_ui::palette_tag(), "")
            .replace(openlens_ui::filters_tag(), "")
            .replace(openlens_ui::toast_tag(), "")
            .replace(openlens_ui::info_tag(), "");
        assert!(
            !html.contains("style=") && !rest.contains("<script"),
            "{uri}"
        );
    }
    for uri in [
        "/p/default/people/ana",
        "/p/default/people/ana?confirm=wipe",
        "/p/default/flags-edit?key=editor&confirm=forget",
        "/p/default/settings/data?confirm=everything",
    ] {
        let html = body_text(get(&h, uri, Some(&owner), false).await).await;
        assert!(!html.contains("<dialog"), "{uri}");
    }
    for (uri, body) in [
        ("/p/default/people/ana/forget", ""),
        ("/p/default/people/ana/forget", "confirm="),
        ("/p/default/flags/editor/delete", ""),
        ("/p/default/settings/delete", "confirm=+"),
        ("/p/default/settings/erase-data", ""),
        ("/p/default/settings/erase-data", "confirm=nope"),
    ] {
        assert_eq!(
            post_form(&h, uri, &owner, body).await,
            StatusCode::BAD_REQUEST,
            "{uri} {body:?}"
        );
    }
    let export =
        body_text(get(&h, "/p/default/people/ana/export.json", Some(&owner), false).await).await;
    assert!(export.contains("note_saved"), "nothing was forgotten");
    assert_eq!(h.state.meta.flags("default").unwrap().len(), 1);
    assert!(h.state.meta.project("default").unwrap().is_some());
}

#[tokio::test]
async fn the_audit_log_names_the_scoped_token_that_acted() {
    let h = harness();
    let (token, plain) = h
        .state
        .meta
        .create_api_token("write", None, "ci-agent", openlens_meta::OWNER)
        .unwrap();
    let map = "features:\n  - key: export-pdf\n    name: Export to PDF\n    entry: { routes: ['/export'] }\n";
    for (bearer, forged) in [(plain.as_str(), true), ("adm_test", false)] {
        let mut req = Request::put("/api/projects/default/feature-map")
            .header("authorization", format!("Bearer {bearer}"));
        if forged {
            // A client cannot name another token: the layer drops this.
            req = req.header("x-openlens-scope-token", "tok_someone_else");
        }
        let r = router(h.state.clone())
            .oneshot(req.body(Body::from(map)).unwrap())
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
    }
    let saves: Vec<String> = h
        .state
        .meta
        .audit_log(50)
        .unwrap()
        .into_iter()
        .filter(|e| e.3 == "feature_map.save")
        .map(|e| e.1)
        .collect();
    assert_eq!(saves.len(), 2, "{saves:?}");
    let scoped = saves.iter().find(|a| a.contains(&token.id));
    assert!(
        scoped.is_some_and(|a| a.contains("ci-agent") && !a.contains("admin")),
        "{saves:?}"
    );
    assert!(
        saves
            .iter()
            .any(|a| a.contains("admin token") && !a.contains("ci-agent")),
        "{saves:?}"
    );
    assert!(
        !saves.iter().any(|a| a.contains("tok_someone_else")),
        "{saves:?}"
    );
}

/// Revoking a link that does not exist says so instead of redirecting as
/// if it worked.
#[tokio::test]
async fn revoking_an_unknown_share_link_is_not_reported_as_done() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let status = post_form(
        &h,
        "/p/default/settings/share/sl_nope/revoke",
        &owner,
        "confirm=revoke",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Files of a project that no longer exists (written by a late flush
/// after its delete) are swept; a live project's files stay.
#[tokio::test]
async fn files_of_deleted_projects_are_swept() {
    let h = harness();
    let ghost = h.state.data_dir.join("replay").join("project=ghost");
    let live = h.state.data_dir.join("replay").join("project=default");
    let ghost_events = openlens_storage::project_dir(&h.state.data_dir, "ghost").unwrap();
    for d in [&ghost, &live, &ghost_events] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("f"), b"x").unwrap();
    }
    assert!(openlens_server::sweep_deleted_projects(&h.state) > 0);
    assert!(!ghost.exists() && !ghost_events.exists());
    assert!(live.exists());
}

/// Deleting a project through the API also removes its icon and the
/// markers of its cold days.
#[tokio::test]
async fn a_deleted_project_leaves_no_icon_and_no_cold_marker() {
    let h = harness();
    let icon = h.state.data_dir.join("icons").join("default.img");
    let cold = h.state.data_dir.join("cold").join("project=default");
    std::fs::create_dir_all(icon.parent().unwrap()).unwrap();
    std::fs::create_dir_all(&cold).unwrap();
    std::fs::write(&icon, b"x").unwrap();
    std::fs::write(cold.join("date=2026-01-01"), b"a.parquet\n").unwrap();
    let r = router(h.state.clone())
        .oneshot(
            Request::delete("/api/projects/default?confirm=default")
                .header("authorization", "Bearer adm_test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert!(!icon.exists() && !cold.exists());
}

/// The recording of the visit that led to a sign-up has the anonymous id
/// it began with: it is shown with the person, and goes with them, also
/// when a first erasure could not finish.
#[tokio::test]
async fn a_visit_recorded_before_the_sign_in_is_the_persons() {
    let h = harness();
    let body = serde_json::json!({
        "key": h.key,
        "batch": [
            {"event": "$pageview", "distinct_id": "anon-1", "session_id": "visit-1", "properties": {"$pathname": "/"}},
            {"event": "$identify", "distinct_id": "ana", "session_id": "visit-1", "properties": {"$anon_distinct_id": "anon-1"}},
            {"event": "note_saved", "distinct_id": "ana", "session_id": "visit-1"}
        ]
    });
    let (status, _) = post(&h, "/capture", body.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    for (session, who) in [("visit-1", "anon-1"), ("visit-2", "bo")] {
        let chunk = serde_json::json!({
            "key": h.key, "session_id": session, "distinct_id": who, "seq": 0,
            "events": [{"type": 2, "timestamp": 1}]
        });
        let (status, _) = post(&h, "/r", chunk.to_string().into_bytes(), false).await;
        assert_eq!(status, StatusCode::OK);
    }
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/people/ana", Some(&owner), false).await).await;
    assert!(page.contains("Recordings"), "{page}");
    assert!(!page.contains("No recorded session."), "{page}");
    let page = body_text(get(&h, "/p/default/replays?u=ana", Some(&owner), false).await).await;
    assert!(page.contains("visit-1"), "{page}");
    assert!(!page.contains("visit-2"), "{page}");
    let api = "/api/projects/default/replays?distinct_id=ana";
    let listed = body_text(get(&h, api, None, true).await).await;
    assert!(listed.contains("visit-1") && !listed.contains("visit-2"));

    // The erasure cannot tell whose this recording is: it does not say that
    // the person is forgotten.
    let recording = h.state.data_dir.join("replay/project=default/visit-1");
    let info = std::fs::read(recording.join("info.json")).unwrap();
    std::fs::write(recording.join("info.json"), b"{").unwrap();
    let forget = "/p/default/people/ana/forget";
    assert_eq!(
        post_form(&h, forget, &owner, "confirm=ana").await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert!(recording.exists());
    // Tried again once it can, it still knows the anonymous id.
    std::fs::write(recording.join("info.json"), info).unwrap();
    assert_eq!(
        post_form(&h, forget, &owner, "confirm=ana").await,
        StatusCode::OK
    );
    assert!(!recording.exists());
    assert!(
        h.state
            .data_dir
            .join("replay/project=default/visit-2")
            .exists()
    );
}
