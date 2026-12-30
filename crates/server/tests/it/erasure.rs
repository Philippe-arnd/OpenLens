//! Erasing a person from the app that measures them (#1235): a token that
//! does only that (D-300), and leaving against withdrawing (D-301).

use super::team::api_as;
use super::*;

const TOKENS: &str = "/api/tokens";

async fn capture(h: &Harness, events: serde_json::Value) {
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (s, _) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

async fn stored(h: &Harness, who: &str) -> i64 {
    let sql = format!("SELECT count(*) AS n FROM raw_events WHERE distinct_id = '{who}'");
    let r = h.state.query.sql("default", &sql).await.unwrap();
    r.rows[0]["n"].as_i64().unwrap()
}

/// An erase token of the project `default`, made through the API.
async fn erase_token(h: &Harness) -> String {
    let body = r#"{"scope":"erase","projects":["default"],"label":"leavers"}"#;
    let (s, v) = api_as(h, "POST", TOKENS, "adm_test", body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn an_erase_token_is_made_for_one_known_project() {
    let h = harness();
    h.state.meta.create_project("Shop", None).unwrap();
    for body in [
        r#"{"scope":"erase","label":"x"}"#,
        r#"{"scope":"erase","label":"x","projects":[]}"#,
        r#"{"scope":"erase","label":"x","projects":["default","shop"]}"#,
        r#"{"scope":"erase","label":"x","projects":["defualt"]}"#,
        // An empty list is no project, whatever the token.
        r#"{"scope":"read","label":"x","projects":[]}"#,
        r#"{"scope":"admin","label":"x","projects":[]}"#,
    ] {
        let (s, _) = api_as(&h, "POST", TOKENS, "adm_test", body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{body}");
    }
    assert!(h.state.meta.api_tokens().unwrap().is_empty());
    erase_token(&h).await;
    // The same through the settings form.
    let owner = login_cookie(&h).await;
    let form = |projects: &str| format!("label=x&scope=erase&owner=owner{projects}");
    let (status, page) = post_form_body(&h, "/settings/tokens", &owner, &form("")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(page.contains("exactly one project: name it"), "{page}");
    assert!(
        page.contains("value=\"erase\" checked"),
        "what was typed stays"
    );
    let one = form("&project=shop");
    let (_, page) = post_form_body(&h, "/settings/tokens", &owner, &one).await;
    assert!(page.contains("Your new token"), "{page}");
}

/// What the app is told is the same for someone known, someone unknown and
/// someone erased before. An admin is told how much it was.
#[tokio::test]
async fn an_erase_token_is_not_told_who_was_known() {
    let h = harness();
    let token = erase_token(&h).await;
    capture(
        &h,
        serde_json::json!([
            { "event": "note_saved", "distinct_id": "ana" },
            { "event": "note_saved", "distinct_id": "bo" }
        ]),
    )
    .await;
    let path = |who: &str| format!("/api/projects/default/people/{who}/forget");
    let done = serde_json::json!({ "done": true });
    for who in ["ana", "ana", "nobody"] {
        let said = api_as(&h, "DELETE", &path(who), &token, "").await;
        assert_eq!(said, (StatusCode::OK, done.clone()), "{who}");
    }
    assert_eq!((stored(&h, "ana").await, stored(&h, "bo").await), (0, 1));
    let (s, said) = api_as(&h, "DELETE", &path("bo"), "adm_test", "").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(said["events_removed"], 1, "{said}");
    // The versioned address is the same route.
    let v1 = path("ana").replace("/api/", "/api/v1/");
    assert_eq!(api_as(&h, "DELETE", &v1, &token, "").await.1, done);
    // Another project, and one that does not exist.
    for project in ["shop", "elsewhere"] {
        let path = path("ana").replace("default", project);
        let (s, _) = api_as(&h, "DELETE", &path, &token, "").await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
    let nowhere = path("ana").replace("default", "nowhere");
    let (s, _) = api_as(&h, "DELETE", &nowhere, "adm_test", "").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Not a person, or a reason nobody knows.
    let long = "x".repeat(201);
    let unknown = format!("{}?reason=moved", path("ana"));
    for path in [path("$server"), path(&long), unknown] {
        let (s, _) = api_as(&h, "DELETE", &path, &token, "").await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{path}");
    }
    // The audit log says which token.
    let log = h.state.meta.audit_log(50).unwrap();
    let by_token = |r: &&(i64, String, Option<String>, String, String)| {
        r.1.contains("\"leavers\"") && r.3 == "person.forget"
    };
    assert_eq!(log.iter().filter(by_token).count(), 4, "{log:?}");
}

/// An id is read as an event's is: without the spaces around it.
#[tokio::test]
async fn an_erasure_reads_an_id_as_an_event_does() {
    let h = harness();
    let token = erase_token(&h).await;
    let visit = |who: &str| serde_json::json!({ "event": "note_saved", "distinct_id": who });
    capture(&h, serde_json::json!([visit(" ana\n"), visit("bo")])).await;
    assert_eq!(stored(&h, "ana").await, 1);
    let path = |who: &str| format!("/api/projects/default/people/{who}/forget");
    let (s, _) = api_as(&h, "DELETE", &path("%20ana%0A"), &token, "").await;
    assert_eq!(s, StatusCode::OK);
    capture(&h, serde_json::json!([visit("ana")])).await;
    assert_eq!((stored(&h, "ana").await, stored(&h, "bo").await), (0, 1));
    for nobody in ["%20", "%20$server%20"] {
        let (s, _) = api_as(&h, "DELETE", &path(nobody), &token, "").await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{nobody}");
    }
}

/// A recording has its person's id as their events have it.
#[tokio::test]
async fn a_recording_is_of_the_same_person_as_the_events() {
    let h = harness();
    let token = erase_token(&h).await;
    let send = async |session: &str, who: &str| {
        let chunk = serde_json::json!({
            "key": h.key, "session_id": session, "distinct_id": who, "seq": 0,
            "events": [{ "type": 2, "timestamp": chrono::Utc::now().timestamp_millis() }]
        });
        post(&h, "/r", chunk.to_string().into_bytes(), false)
            .await
            .0
    };
    let exists = |session| openlens_replay::exists(&h.state.data_dir, "default", session);
    assert_eq!(send("before", " ana ").await, StatusCode::OK);
    assert!(exists("before"));
    let path = "/api/projects/default/people/ana/forget";
    let (s, _) = api_as(&h, "DELETE", path, &token, "").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(send("after", " ana ").await, StatusCode::OK);
    assert!(!exists("before") && !exists("after"));
    // An id that no event can have.
    for who in ["  ".to_owned(), "é".repeat(101)] {
        assert_eq!(send("nobody", &who).await, StatusCode::BAD_REQUEST);
    }
    assert!(!exists("nobody"));
}

/// A write token erased people before 0.20: it does not any more.
#[tokio::test]
async fn a_write_token_erases_nobody() {
    let h = harness();
    let body = r#"{"scope":"write","label":"wiring"}"#;
    let (_, v) = api_as(&h, "POST", TOKENS, "adm_test", body).await;
    let write = v["token"].as_str().unwrap();
    capture(
        &h,
        serde_json::json!([{ "event": "note_saved", "distinct_id": "ana" }]),
    )
    .await;
    let path = "/api/projects/default/people/ana/forget";
    let (s, _) = api_as(&h, "DELETE", path, write, "").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(stored(&h, "ana").await, 1);
}

/// An erasure that cannot finish says to come back, and the next call
/// finishes it.
#[tokio::test]
async fn an_erase_token_is_told_to_come_back_until_it_is_done() {
    let h = harness();
    let token = erase_token(&h).await;
    capture(
        &h,
        serde_json::json!([{ "event": "note_saved", "distinct_id": "ana" }]),
    )
    .await;
    // The recordings cannot be listed: the erasure stops there.
    let replays = h.state.data_dir.join("replay");
    std::fs::write(&replays, "not a folder").unwrap();
    let ask = async || {
        let req = Request::delete("/api/projects/default/people/ana/forget")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        router(h.state.clone()).oneshot(req).await.unwrap()
    };
    let r = ask().await;
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(r.headers().contains_key("retry-after"));
    let said = body_text(r).await;
    assert!(said.contains("send the same call again"), "{said}");
    std::fs::remove_file(&replays).unwrap();
    assert_eq!(ask().await.status(), StatusCode::OK);
    assert_eq!(stored(&h, "ana").await, 0);
}

/// Someone who withdraws from detailed measurement can accept it again: what
/// they did before is gone for good, also when it comes late, and what they
/// do after is measured, also once someone else is erased.
#[tokio::test]
async fn someone_who_withdrew_is_measured_again_from_then_on() {
    let h = harness();
    let token = erase_token(&h).await;
    let at = |seconds: i64| {
        let t = chrono::Utc::now() + chrono::Duration::seconds(seconds);
        t.to_rfc3339()
    };
    let visit = |who: &str, at: String| {
        serde_json::json!({ "event": "$identify", "distinct_id": who, "timestamp": at,
            "properties": { "$role": "nurse" } })
    };
    let old = at(-3_600);
    let both = [visit("ana", old.clone()), visit("bo", old.clone())];
    capture(&h, serde_json::json!(both)).await;
    let path = |who: &str, reason: &str| {
        format!("/api/projects/default/people/{who}/forget?reason={reason}")
    };
    let ask = async |who: &str, reason: &str| {
        let (s, v) = api_as(&h, "DELETE", &path(who, reason), &token, "").await;
        assert_eq!(s, StatusCode::OK, "{v}");
    };
    ask("ana", "withdraw").await;
    ask("bo", "leave").await;
    assert_eq!((stored(&h, "ana").await, stored(&h, "bo").await), (0, 0));

    // They accept again; something from before was still on its way.
    let now = at(0);
    let late = [
        visit("ana", old),
        visit("ana", now.clone()),
        visit("bo", now),
    ];
    capture(&h, serde_json::json!(late)).await;
    assert_eq!((stored(&h, "ana").await, stored(&h, "bo").await), (1, 0));
    let meta = &h.state.meta;
    assert!(meta.person("default", "ana").unwrap().is_some());
    assert!(meta.person("default", "bo").unwrap().is_none());

    // An erasure looks for everyone erased before.
    ask("cy", "leave").await;
    assert_eq!(stored(&h, "ana").await, 1);
    // They leave: nothing of theirs is taken from then on.
    ask("ana", "leave").await;
    ask("ana", "withdraw").await;
    capture(&h, serde_json::json!([visit("ana", at(0))])).await;
    assert_eq!(stored(&h, "ana").await, 0);
}

/// An import and a recording go by the same moment as an event.
#[tokio::test]
async fn an_import_and_a_recording_follow_a_withdrawal_too() {
    let h = harness();
    let now = chrono::Utc::now();
    let moment = now - chrono::Duration::hours(1);
    let ids = ["ana".to_owned()];
    let meta = &h.state.meta;
    meta.forget_until("default", &ids, moment.timestamp_micros())
        .unwrap();
    let ago = |hours: i64| now - chrono::Duration::hours(hours);
    let line = |hours: i64| {
        serde_json::json!({ "event": "note_saved", "distinct_id": "ana",
            "timestamp": ago(hours).to_rfc3339() })
    };
    let body = format!("{}\n{}\n", line(2), line(0));
    let import = "/api/projects/default/import";
    let (s, said) = api_as(&h, "POST", import, "adm_test", &body).await;
    assert_eq!(s, StatusCode::OK, "{said}");
    assert_eq!(said["accepted_events"], 1, "{said}");
    for (session, hours) in [("before", 2), ("after", 0)] {
        let chunk = serde_json::json!({
            "key": h.key, "session_id": session, "distinct_id": "ana", "seq": 0,
            "events": [{ "type": 2, "timestamp": ago(hours).timestamp_millis() }]
        });
        let (s, _) = post(&h, "/r", chunk.to_string().into_bytes(), false).await;
        assert_eq!(s, StatusCode::OK);
    }
    let exists = |session| openlens_replay::exists(&h.state.data_dir, "default", session);
    assert!(!exists("before") && exists("after"));
}

/// A flag's list of users keeps nobody who is erased, whatever the reason,
/// nor the anonymous ids linked to them. An empty list is everyone, so the
/// flag that loses its last user is switched off, and is for nobody after.
#[tokio::test]
async fn a_flag_does_not_keep_someone_who_is_erased() {
    let h = harness();
    let token = erase_token(&h).await;
    let meta = &h.state.meta;
    let linked = |who: &str, anon: &str| {
        serde_json::json!({ "event": "$identify", "distinct_id": who,
            "properties": { "$anon_distinct_id": anon } })
    };
    let people = [linked("ana", "a-1"), linked("cy", "c-1")];
    capture(&h, serde_json::json!(people)).await;
    let save = |key: &str, users: &[&str]| {
        // `later` is of a version this one does not know.
        let json = serde_json::json!({ "key": key, "enabled": true, "users": users, "later": 7 });
        meta.save_flag("default", key, &json.to_string()).unwrap();
    };
    save("both", &["ana", "a-1", "bo", "cy"]);
    save("everyone", &[]);
    save("theirs", &["a-1", "ana"]);
    save("withdrawn", &["cy", "c-1"]);
    let flags = || -> Vec<(bool, serde_json::Value)> {
        let read = |json: &String| {
            let f: serde_json::Value = serde_json::from_str(json).unwrap();
            assert_eq!(f["later"], 7, "{f}");
            (f["enabled"] == true, f["users"].clone())
        };
        meta.flags("default").unwrap().iter().map(read).collect()
    };
    for path in ["ana/forget", "cy/forget?reason=withdraw"] {
        let path = format!("/api/projects/default/people/{path}");
        let (s, v) = api_as(&h, "DELETE", &path, &token, "").await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let none = serde_json::json!([]);
    let nobody = serde_json::json!(["(erased)"]);
    let after = [
        (true, serde_json::json!(["bo"])),
        (true, none),
        (false, nobody.clone()),
        (false, nobody),
    ];
    assert_eq!(flags(), after);
    // The audit log says which flags, and never who.
    let log = meta.audit_log(50).unwrap();
    let mut said: Vec<&str> = (log.iter().filter(|r| r.3 == "flag.forget"))
        .map(|r| r.4.as_str())
        .collect();
    said.sort_unstable();
    let off = |key: &str| format!("{key}: nobody is left in its list, so it is off");
    let (theirs, withdrawn) = (off("theirs"), off("withdrawn"));
    assert_eq!(said, ["both", "both", theirs.as_str(), withdrawn.as_str()]);
}

/// Nor do the accounts and the rules of a flag, which is on for nobody more
/// than before.
#[tokio::test]
async fn a_flag_that_names_someone_erased_elsewhere_reaches_no_one_else() {
    let h = harness();
    let token = erase_token(&h).await;
    let meta = &h.state.meta;
    let flag = serde_json::json!({
        "key": "beta", "enabled": true, "rollout": 100, "accounts": ["ana", "acme"],
        "rules": [
            { "property": "customer", "op": "in", "values": ["Ana"] },
            { "property": "team", "op": "not_in", "values": ["ana", "red"] },
            { "property": "plan", "op": "in", "values": ["ana"] },
        ],
    });
    meta.save_flag("default", "beta", &flag.to_string())
        .unwrap();
    let path = "/api/projects/default/people/ana/forget";
    let (s, v) = api_as(&h, "DELETE", path, &token, "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let stored = meta.flags("default").unwrap().remove(0);
    let flag: openlens_flags::Flag = serde_json::from_str(&stored).unwrap();
    assert_eq!(flag.validate(), Ok(()), "it can still be changed");
    assert_eq!(
        (flag.enabled, &flag.accounts[..]),
        (true, &["acme".to_owned()][..])
    );
    let values: Vec<&[String]> = flag.rules.iter().map(|r| &r.values[..]).collect();
    // A plan is not a person, whatever its name.
    assert_eq!(values, [&["(erased)"][..], &["red", "(erased)"], &["ana"]]);
    let on = |customer: &str| {
        let properties = [("customer", customer), ("team", "blue"), ("plan", "ana")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()));
        flag.is_on(&openlens_flags::Subject {
            distinct_id: "bo",
            properties: &properties,
            ..Default::default()
        })
    };
    assert!(!on("bo") && !on(""));
}

/// What the team wrote on a recording goes with it.
#[tokio::test]
async fn the_comments_on_a_recording_go_with_it() {
    let h = harness();
    let token = erase_token(&h).await;
    let meta = &h.state.meta;
    let now = chrono::Utc::now();
    let chunk = serde_json::value::RawValue::from_string("[]".into()).unwrap();
    for (session, who) in [("s-ana", "ana"), ("s-bo", "bo")] {
        openlens_replay::append(&h.state.data_dir, "default", session, who, 0, &chunk, now)
            .unwrap();
        for at in [0, 1_500] {
            meta.add_replay_comment("default", session, at, "owner", "owner", "Look here")
                .unwrap();
        }
    }
    let path = "/api/projects/default/people/ana/forget";
    let (s, v) = api_as(&h, "DELETE", path, &token, "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let left = meta.replay_comment_counts("default").unwrap();
    assert_eq!(left, [("s-bo".to_owned(), 2)]);
}

/// Somebody erased is no longer among the people of a period, as soon as the
/// erasure is done.
#[tokio::test]
async fn someone_erased_leaves_the_list_of_people_at_once() {
    let h = harness();
    let at = (chrono::Utc::now() - chrono::Duration::days(2)).to_rfc3339();
    let click = |who: &str| serde_json::json!({ "event": "note_saved", "distinct_id": who, "timestamp": at });
    capture(&h, serde_json::json!([click("ana"), click("bo")])).await;
    let listed = async || {
        let r = get(&h, "/api/projects/default/people?period=week", None, true).await;
        assert_eq!(r.status(), StatusCode::OK);
        let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
        let people = v["people"].as_array().unwrap().iter();
        let ids: Vec<String> = people.map(|p| p["id"].as_str().unwrap().into()).collect();
        (ids, v["totals"]["all"].as_i64().unwrap())
    };
    assert_eq!(listed().await, (vec!["ana".to_owned(), "bo".into()], 2));
    let path = "/api/projects/default/people/ana/forget";
    let (s, v) = api_as(&h, "DELETE", path, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(listed().await, (vec!["bo".to_owned()], 1));
}
