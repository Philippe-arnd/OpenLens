//! Import and export: nothing lost, nothing counted twice, nothing left out
//! in silence.

use super::*;

async fn import(h: &Harness, project: &str, body: String) -> (StatusCode, serde_json::Value) {
    let req = Request::post(format!("/api/projects/{project}/import"))
        .header("authorization", "Bearer adm_test")
        .body(Body::from(body))
        .unwrap();
    let r = router(h.state.clone()).oneshot(req).await.unwrap();
    let status = r.status();
    let body = body_text(r).await;
    (status, serde_json::from_str(&body).unwrap_or_default())
}

async fn count(h: &Harness, project: &str) -> i64 {
    let sql = "SELECT count(*) AS n FROM raw_events";
    let r = h.state.query.sql(project, sql).await.unwrap();
    r.rows[0]["n"].as_i64().unwrap()
}

fn days_ago(n: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now() - chrono::Duration::days(n)
}

fn saved(who: &str, at: chrono::DateTime<chrono::Utc>) -> serde_json::Value {
    serde_json::json!({
        "event": "entry_saved", "distinct_id": who, "timestamp": at.to_rfc3339(),
    })
}

/// A cold day, as its marker says it.
fn on_s3(h: &Harness, day: &str) -> std::path::PathBuf {
    let dir = h.state.data_dir.join("cold/project=default");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join(format!("date={day}"));
    std::fs::write(&marker, "").unwrap();
    marker
}

/// A longer export of the same data adds only its new events, and two lines
/// that are the same in one file stay two events.
#[tokio::test]
async fn a_longer_file_adds_only_its_new_lines() {
    let h = harness();
    let (twin, other) = (saved("u1", days_ago(9)), saved("u1", days_ago(8)));
    let user = serde_json::json!({
        "type": "person", "id": "u1", "plan": "free", "created_at": days_ago(9).to_rfc3339(),
    });
    let first = format!("{user}\n{twin}\n{twin}");
    assert_eq!(import(&h, "default", first.clone()).await.0, StatusCode::OK);
    assert_eq!(count(&h, "default").await, 3, "the user and the twins");
    // A week later: the plan changed and there is one more event.
    let mut user = user;
    user["plan"] = "pro".into();
    let longer = format!("{user}\n{twin}\n{twin}\n{other}");
    assert_eq!(import(&h, "default", longer).await.0, StatusCode::OK);
    assert_eq!(count(&h, "default").await, 4);
    let u1 = h.state.meta.person("default", "u1").unwrap().unwrap();
    assert_eq!(u1.plan.as_deref(), Some("pro"));
    // The third twin of the file, in its next chunk.
    let mut third = twin.clone();
    third["repeat"] = 2.into();
    assert_eq!(
        import(&h, "default", third.to_string()).await.0,
        StatusCode::OK
    );
    assert_eq!(count(&h, "default").await, 5);
}

/// `line` as `openlens-cli import` sends it when an earlier chunk had it.
fn again(line: &serde_json::Value, times: u64) -> String {
    line.to_string()
        .replacen('{', &format!("{{\"repeat\":{times},"), 1)
}

/// The events 0.19.0 imported have a uuid of their own: a chunk it took is
/// known without the `repeat` that its lines carry since. One taken by this
/// version is told apart from it.
#[tokio::test]
async fn a_chunk_of_the_version_before_is_known_without_its_repeats() {
    let h = harness();
    let (a, b) = (saved("u1", days_ago(9)), saved("u2", days_ago(9)));
    let old = openlens_meta::sha256_hex(&format!("{a}\n{b}"));
    h.state.meta.record_import("default", &old, 2).unwrap();
    let sent = format!("{}\n{b}", again(&a, 1));
    assert_eq!(import(&h, "default", sent).await.0, StatusCode::CONFLICT);
    let sent = format!("{}\n{}", again(&a, 1), saved("u3", days_ago(9)));
    assert_eq!(import(&h, "default", sent).await.0, StatusCode::OK);
    assert_eq!(count(&h, "default").await, 2, "another chunk");

    // A file of one line, many times: its chunks differ by `repeat` only.
    let c = saved("u4", days_ago(9));
    for sent in [c.to_string(), again(&c, 1), again(&c, 2)] {
        assert_eq!(
            import(&h, "default", sent.clone()).await.0,
            StatusCode::OK,
            "{sent}"
        );
        assert_eq!(import(&h, "default", sent).await.0, StatusCode::CONFLICT);
    }
    assert_eq!(count(&h, "default").await, 5);
}

/// A line whose time cannot be read is refused: kept, it would be something
/// that happened today.
#[tokio::test]
async fn a_line_without_a_time_that_can_be_read_is_refused() {
    let h = harness();
    let mut lines = vec![saved("u1", days_ago(9)); 3];
    lines[1]["timestamp"] = "2024-11-23 08:20:00".into();
    lines[2].as_object_mut().unwrap().remove("timestamp");
    for (id, created) in [
        ("a", "2024-11-23"),
        ("b", ""),
        ("c", "2024-11-23T08:20:00Z"),
    ] {
        lines.push(serde_json::json!({ "type": "person", "id": id, "created_at": created }));
    }
    lines.push(serde_json::json!({ "type": "person", "id": "d", "last_seen_at": 1_732_350_000 }));
    let body: Vec<String> = lines.iter().map(ToString::to_string).collect();
    let (status, v) = import(&h, "default", body.join("\n")).await;
    assert_eq!(status, StatusCode::OK);
    let refused: Vec<i64> = v["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["line"].as_i64().unwrap())
        .collect();
    assert_eq!(refused, [2, 3, 4, 7], "{v}");
    assert_eq!(v["persons"], 2, "a user may have no date");
    let today = "SELECT count(*) AS n FROM raw_events WHERE timestamp > now() - INTERVAL '1 day'";
    let r = h.state.query.sql("default", today).await.unwrap();
    assert_eq!(r.rows[0]["n"], 0);
    assert_eq!(count(&h, "default").await, 2);
}

/// A time in the future is refused too, with its reason: kept, it would be
/// something that happened today. A clock may be a little ahead.
#[tokio::test]
async fn a_line_from_the_future_is_refused() {
    let h = harness();
    let hours = |n: i64| chrono::Utc::now() + chrono::Duration::hours(n);
    let person = |id: &str, field: &str, at: chrono::DateTime<chrono::Utc>| {
        let mut line = serde_json::json!({ "type": "person", "id": id });
        line[field] = at.to_rfc3339().into();
        line
    };
    let lines = [
        saved("u1", hours(24)),
        person("u2", "created_at", hours(24 * 365)),
        person("u3", "last_seen_at", hours(24)),
        saved("u4", hours(0) + chrono::Duration::minutes(30)),
    ];
    let body: Vec<String> = lines.iter().map(ToString::to_string).collect();
    let (status, v) = import(&h, "default", body.join("\n")).await;
    assert_eq!(status, StatusCode::OK);
    let refused = v["rejected"].as_array().unwrap();
    let numbers: Vec<_> = refused.iter().map(|r| r["line"].as_i64()).collect();
    assert_eq!(numbers, [Some(1), Some(2), Some(3)], "{v}");
    assert!(
        refused
            .iter()
            .all(|r| r["reason"].as_str().unwrap().contains("future")),
        "{v}"
    );
    assert_eq!(v["accepted_events"], 1, "{v}");
    assert_eq!(v["persons"], 0, "{v}");
    assert_eq!(count(&h, "default").await, 1);
    assert!(h.state.meta.person("default", "u2").unwrap().is_none());
}

/// A day exported from one server and imported on another keeps its pages,
/// its people and its properties.
#[tokio::test]
async fn an_exported_day_is_imported_whole() {
    let h = harness();
    let event = serde_json::json!({
        "event": "entry_saved", "distinct_id": "u1", "session_id": "s1",
        "properties": {
            "$current_url": "https://app.example.com/entries?ref=mail", "$pathname": "/entries",
            "$feature": "entries", "$role": "owner", "$account": "acme", "$plan": "pro",
            "$environment": "staging", "$release": "1.4.2", "$flags": "beta-x,new-nav", "seats": 3,
        },
    });
    let sent = serde_json::json!({ "key": h.key, "batch": [event] });
    post(&h, "/capture", sent.to_string().into_bytes(), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let today = chrono::Utc::now().format("%Y-%m-%d");
    let uri = format!("/api/projects/default/export?date={today}");
    let file = body_text(get(&h, &uri, None, true).await).await;
    let copy = h.state.meta.create_project("Copy", None).unwrap().id;
    let (status, v) = import(&h, &copy, file).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["accepted_events"], 1, "{v}");
    let row = async |project: &str| {
        let sql = "SELECT uuid, session_id, CAST(timestamp AS VARCHAR) AS moment, url, path, feature, \
                   role, account, plan, environment, release, flags, properties FROM raw_events";
        let r = h.state.query.sql(project, sql).await.unwrap();
        r.rows[0].clone()
    };
    let (mut before, mut after) = (row("default").await, row(&copy).await);
    assert_eq!(before["feature"], "entries");
    assert_eq!(before["flags"], "beta-x,new-nav");
    let props = |v: Option<serde_json::Value>| -> serde_json::Value {
        serde_json::from_str(v.unwrap().as_str().unwrap()).unwrap()
    };
    let (was, mut is) = (
        props(before.remove("properties")),
        props(after.remove("properties")),
    );
    assert_eq!(after, before);
    assert_eq!(
        is.as_object_mut().unwrap().remove("$backfill"),
        Some(serde_json::Value::Bool(true))
    );
    assert_eq!(is, was);
}

/// An export of another tool with an empty page: the event was on none, and
/// is no visit of the home page.
#[tokio::test]
async fn an_event_with_an_empty_address_is_on_no_page() {
    let h = harness();
    let mut lines = vec![saved("u1", days_ago(9)); 2];
    lines[0]["properties"] = serde_json::json!({ "$current_url": "", "$pathname": "/" });
    lines[1]["properties"] =
        serde_json::json!({ "$current_url": "https://app.example.com/", "$pathname": "/" });
    let body = format!("{}\n{}", lines[0], lines[1]);
    assert_eq!(import(&h, "default", body).await.0, StatusCode::OK);
    let sql = "SELECT count(*) AS n, count(path) AS paths FROM raw_events";
    let r = h.state.query.sql("default", sql).await.unwrap();
    assert_eq!(r.rows[0]["n"], 2);
    assert_eq!(r.rows[0]["paths"], 1);
}

/// An event keeps its own uuid, and the same one in another project is
/// another event.
#[tokio::test]
async fn an_imported_event_keeps_its_uuid_in_each_project() {
    let h = harness();
    let copy = h.state.meta.create_project("Copy", None).unwrap().id;
    let mut line = saved("u1", days_ago(9));
    let uuid = "0191f0c0-0000-7000-8000-000000000001";
    line["uuid"] = uuid.into();
    for project in ["default", copy.as_str()] {
        assert_eq!(
            import(&h, project, line.to_string()).await.0,
            StatusCode::OK
        );
        assert_eq!(count(&h, project).await, 1, "{project}");
    }
    let sql = "SELECT uuid FROM raw_events";
    let r = h.state.query.sql(&copy, sql).await.unwrap();
    assert_eq!(r.rows[0]["uuid"], uuid);
}

/// An import keeps no role, account or plan beside a daily id, as capture
/// (D-295).
#[tokio::test]
async fn an_imported_daily_id_has_no_role_account_or_plan_beside_it() {
    let h = harness();
    let line = |who: &str| {
        let mut e = saved(who, days_ago(3));
        e["properties"] =
            serde_json::json!({ "$role": "owner", "$account": "acme", "$plan": "pro" });
        e.to_string()
    };
    let body = [line(&format!("cku_{:020x}", 7)), line("ana")].join("\n");
    assert_eq!(import(&h, "default", body).await.0, StatusCode::OK);
    assert_eq!(count(&h, "default").await, 2);
    for column in ["role", "account", "plan"] {
        let sql = format!("SELECT distinct_id FROM raw_events WHERE {column} IS NOT NULL");
        let r = h.state.query.sql("default", &sql).await.unwrap();
        let who: Vec<_> = r.rows.iter().map(|row| &row["distinct_id"]).collect();
        assert_eq!(who, ["ana"], "{column}");
    }
}

/// The people of an anonymous app that moved here are counted from the day
/// of their first event, not from the day of the import: the average of a
/// month is not the sum of its days (D-322).
#[tokio::test]
async fn imported_anonymous_people_are_counted_from_their_first_day() {
    let h = harness();
    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();
    let now = chrono::Utc::now();
    let at = |days: i64| now - chrono::Duration::days(days);
    // Somebody new each day, as the ids of a day are.
    let file = |days: std::ops::Range<i64>| {
        let line = |n: i64| saved(&format!("cku_{n:020x}"), at(n)).to_string();
        days.map(line).collect::<Vec<_>>().join("\n")
    };
    let since = || h.state.meta.anonymous_users_since("default").unwrap();
    // The last ten days, then the ten before, then a day in between.
    for (days, first) in [(0..10, 9), (10..20, 19), (25..26, 25), (20..21, 25)] {
        let (status, v) = import(&h, "default", file(days)).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(since(), Some(at(first).timestamp()));
        let r = get(&h, "/api/projects/default/board", None, true).await;
        let board: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
        assert_eq!(board["users"]["mau"], 1, "{}", board["users"]);
    }
}

#[tokio::test]
async fn an_import_is_refused_on_a_nearly_full_disk_as_captures_are() {
    let mut h = harness();
    let room = h.state.disk_space;
    h.state.disk_space = |_| Some((1, 100));
    let body = saved("ana", days_ago(9)).to_string();
    let (status, _) = import(&h, "default", body.clone()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    // Taken once there is room.
    h.state.disk_space = room;
    let (status, v) = import(&h, "default", body).await;
    assert_eq!(
        (status, v["accepted_events"].as_i64()),
        (StatusCode::OK, Some(1))
    );
}

#[tokio::test]
async fn an_import_does_not_bring_back_an_erased_person() {
    let h = harness();
    h.state.meta.forget("default", &["ana".to_owned()]).unwrap();
    let ana = serde_json::json!({ "type": "person", "id": "ana", "role": "admin" });
    let body = format!(
        "{ana}\n{}\n{}",
        saved(" ana ", days_ago(9)),
        saved("bo", days_ago(9))
    );
    let (status, v) = import(&h, "default", body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["accepted_events"], 1);
    assert_eq!(v["rejected"].as_array().unwrap().len(), 2, "{v}");
    assert!(h.state.meta.person("default", "ana").unwrap().is_none());
    assert_eq!(count(&h, "default").await, 1);
}

/// The events of someone measured anonymously are imported, and nobody is
/// kept under the id of a day.
#[tokio::test]
async fn an_id_of_one_day_is_not_imported_as_a_person() {
    let h = harness();
    let ids = ["ck_", "cku_"].map(|kind| format!("{kind}0123456789abcdef0123"));
    let [visitor, user] = ids.each_ref();
    let person = |id: &str| serde_json::json!({ "type": "person", "id": id, "role": "nurse" });
    let body = format!(
        "{}\n{}\n{}\n{}",
        person(visitor),
        person(user),
        person("cku_17"),
        saved(user, days_ago(9))
    );
    let (status, v) = import(&h, "default", body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["persons"], 1, "{v}");
    assert_eq!(v["accepted_events"], 1, "{v}");
    let refused = v["rejected"].as_array().unwrap();
    assert_eq!(refused.len(), 2, "{v}");
    assert!(refused[0]["reason"].as_str().unwrap().contains("one day"));
    for id in &ids {
        assert!(h.state.meta.person("default", id).unwrap().is_none());
    }
    let app = h.state.meta.person("default", "cku_17").unwrap();
    assert_eq!(app.unwrap().role.as_deref(), Some("nurse"));
}

#[tokio::test]
async fn a_day_on_s3_is_not_exported_as_an_empty_one() {
    let h = harness();
    let marker = on_s3(&h, "2026-01-01");
    let export = "/api/projects/default/export?date=2026-01-01";
    let r = get(&h, export, None, true).await;
    assert_eq!(r.status(), StatusCode::CONFLICT);
    assert!(body_text(r).await.contains("S3"));
    std::fs::remove_file(marker).unwrap();
    assert_eq!(get(&h, export, None, true).await.status(), StatusCode::OK);
}

/// An export holds its rows in memory until they are sent: the next one
/// waits for that.
#[tokio::test]
async fn one_export_runs_at_a_time() {
    let h = harness();
    post(&h, "/capture", batch(&h.key), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let today = chrono::Utc::now().format("%Y-%m-%d");
    let uri = format!("/api/projects/default/export?date={today}");
    let unread = get(&h, &uri, None, true).await;
    assert_eq!(unread.status(), StatusCode::OK);
    let short = std::time::Duration::from_millis(500);
    let second = tokio::time::timeout(short, get(&h, &uri, None, true)).await;
    assert!(second.is_err(), "the first is not sent yet");
    drop(unread);
    let third = get(&h, &uri, None, true).await;
    assert_eq!(third.status(), StatusCode::OK);
    assert!(!body_text(third).await.is_empty());
}

/// Without the S3 destination, the days that are only there are not left
/// out in silence, and the destination cannot be removed or moved.
#[tokio::test]
async fn days_on_s3_only_keep_their_destination_and_their_place_in_an_export() {
    let h = harness();
    post(&h, "/capture", batch(&h.key), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let marker = on_s3(&h, "2026-01-01");
    let export = "/p/default/people/u1/export.json";
    let r = get(&h, export, Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(body_text(r).await.contains("S3"));

    h.state.meta.set_setting("s3:bucket", "ours").unwrap();
    let bucket = || h.state.meta.setting("s3:bucket").unwrap();
    let change = async |body: &str| post_form(&h, "/settings/storage/s3", &owner, body).await;
    change("action=remove").await;
    change("action=save&bucket=another&access_key=AKID&secret=Secret123").await;
    assert_eq!(bucket().as_deref(), Some("ours"));
    std::fs::remove_file(marker).unwrap();
    change("action=remove").await;
    assert!(bucket().is_none_or(|b| b.is_empty()));
    let r = get(&h, export, Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::OK);
}

/// An S3 that does not answer stops an export only when a day may be there and
/// not here. The export says that S3 was not read.
#[tokio::test]
async fn a_persons_export_does_not_need_s3_when_every_day_is_here() {
    use openlens_storage::rollup;
    let h = harness();
    post(&h, "/capture", batch(&h.key), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let export = async || {
        let r = get(&h, "/p/default/people/u1/export.json", Some(&owner), false).await;
        (r.status(), body_text(r).await)
    };
    let note = "The S3 copy could not be read";
    let (status, body) = export().await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains(note), "S3 is not used");

    // Nothing listens there.
    let dead = "action=save&bucket=ours&endpoint=http%3A%2F%2F127.0.0.1%3A9&access_key=AKID&secret=Secret123";
    post_form(&h, "/settings/storage/s3", &owner, dead).await;
    let (status, body) = export().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(body["note"].as_str().unwrap().contains(note), "{body}");
    assert!(!body["events"].as_array().unwrap().is_empty());

    // The cold tier may have moved a day.
    h.state.meta.set_setting("s3_cold", "on").unwrap();
    assert_eq!(export().await.0, StatusCode::SERVICE_UNAVAILABLE);
    h.state.meta.set_setting("s3_cold", "").unwrap();
    // A day that is marked as moved.
    let marker = on_s3(&h, "2026-01-01");
    assert_eq!(export().await.0, StatusCode::SERVICE_UNAVAILABLE);
    std::fs::remove_file(marker).unwrap();
    assert_eq!(export().await.0, StatusCode::OK);
    // A day whose marker was lost: it has daily tables and no events.
    let day = days_ago(150).date_naive();
    let root = &h.state.data_dir;
    let before = rollup::erasures(root, "default");
    assert!(rollup::write(root, "default", day, before, &rollup::empty()).unwrap());
    assert_eq!(export().await.0, StatusCode::SERVICE_UNAVAILABLE);
}

/// What cannot be read about a person is said, not left out of the export.
#[tokio::test]
async fn a_persons_export_says_what_it_could_not_read() {
    let h = harness();
    post(&h, "/capture", batch(&h.key), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    // Not a folder: it cannot be listed.
    let replays = h.state.data_dir.join("replay");
    std::fs::write(&replays, "").unwrap();
    let export = "/p/default/people/u1/export.json";
    let r = get(&h, export, Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(body_text(r).await.contains("recordings"));
    std::fs::remove_file(&replays).unwrap();
    let r = get(&h, export, Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::OK);
}

/// The flags a person had are stored with each event, so their export has
/// them.
#[tokio::test]
async fn a_persons_export_has_the_flags_of_their_events() {
    let h = harness();
    let seen = serde_json::json!({"event": "$pageview", "distinct_id": "ana", "session_id": "s1",
        "properties": {"$pathname": "/", "$flags": "new-editor"}});
    let body = serde_json::json!({ "key": h.key, "batch": [seen] }).to_string();
    let (s, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let r = get(&h, "/p/default/people/ana/export.json", Some(&owner), false).await;
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_eq!(v["events"][0]["flags"], "new-editor", "{v}");
}

/// An erasure that cannot find the linked ids drops what the person sends
/// from then on and keeps what links them, so that the next one is complete.
#[tokio::test]
async fn an_erasure_that_cannot_read_the_linked_ids_is_finished_by_the_next_one() {
    let h = harness();
    let send = async |events: serde_json::Value| {
        let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
        let (s, _) = post(&h, "/capture", body.into_bytes(), false).await;
        assert_eq!(s, StatusCode::OK);
    };
    // A shared browser: the store keeps its id for `ana` only, so that only
    // the events of `bo` say that it was theirs too.
    let on_anon = serde_json::json!({ "$anon_distinct_id": "anon-1" });
    send(serde_json::json!([
        { "event": "$pageview", "distinct_id": "anon-1" },
        { "event": "$identify", "distinct_id": "bo", "properties": on_anon },
        { "event": "$identify", "distinct_id": "ana", "properties": on_anon },
        { "event": "note_saved", "distinct_id": "cy" }
    ]))
    .await;
    openlens_server::flush_now(&h.state).unwrap();
    assert!(h.state.meta.aliases_of("default", "bo").unwrap().is_empty());
    let forget = async |who: &str| {
        let req = Request::delete(format!("/api/projects/default/people/{who}/forget"))
            .header("authorization", "Bearer adm_test")
            .body(Body::empty())
            .unwrap();
        let r = router(h.state.clone()).oneshot(req).await.unwrap();
        let status = r.status();
        let said: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
        (status, said)
    };
    let stored = async |ids: &str| {
        let sql = format!("SELECT count(*) AS n FROM raw_events WHERE distinct_id IN ({ids})");
        let r = h.state.query.sql("default", &sql).await.unwrap();
        r.rows[0]["n"].as_i64().unwrap()
    };
    let today = chrono::Utc::now().format("%Y-%m-%d");
    let day = format!("events/project=default/date={today}/broken.parquet");
    let broken = h.state.data_dir.join(day);
    std::fs::write(&broken, "not parquet").unwrap();
    let (s, said) = forget("bo").await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    let text = said["message"].as_str().unwrap();
    assert!(text.contains("nothing is erased yet"), "{text}");
    std::fs::remove_file(&broken).unwrap();

    // What they send now is dropped.
    assert!(h.state.meta.is_forgotten("default", "bo").unwrap());
    let before = stored("'bo'").await;
    send(serde_json::json!([{ "event": "note_saved", "distinct_id": "bo" }])).await;
    openlens_server::flush_now(&h.state).unwrap();
    assert_eq!(stored("'bo'").await, before);

    // The erasure of someone else takes out again everyone who was erased:
    // not `bo`, whose link would go with their events.
    assert_eq!(forget("cy").await.0, StatusCode::OK);
    assert_eq!(stored("'cy'").await, 0);
    let (s, said) = forget("bo").await;
    assert_eq!(s, StatusCode::OK, "{said}");
    assert_eq!(said["forgotten"], 2, "{said}");
    assert_eq!(stored("'bo', 'anon-1'").await, 0);
}
