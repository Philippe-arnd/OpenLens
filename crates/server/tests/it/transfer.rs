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

/// A closed day that an import wrote to has its daily tables made again.
#[tokio::test]
async fn an_import_into_a_day_already_rolled_up_reaches_its_tables() {
    use openlens_storage::rollup;
    let h = harness();
    let (at, now) = (days_ago(9), chrono::Utc::now());
    let (root, day) = (h.state.data_dir.as_path(), at.date_naive());
    let (s, _) = import(&h, "default", saved("u1", at).to_string()).await;
    assert_eq!(s, StatusCode::OK);
    rollup::refresh(root, "default", now).unwrap();
    // Another test may erase in between: the write is refused then.
    let write = || rollup::write(root, "default", day, rollup::generation(), &rollup::empty());
    while !write().unwrap() {}
    assert!(rollup::refresh(root, "default", now).unwrap().is_empty());
    let (s, _) = import(&h, "default", saved("u2", at).to_string()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(rollup::refresh(root, "default", now).unwrap(), [day]);
    assert!(!rollup::has(root, "default", day).unwrap());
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

/// An erasure that cannot find the linked ids does nothing and says so.
#[tokio::test]
async fn an_erasure_that_cannot_read_the_linked_ids_is_refused() {
    let h = harness();
    post(&h, "/capture", batch(&h.key), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let forget = || {
        let req = Request::delete("/api/projects/default/people/u1/forget")
            .header("authorization", "Bearer adm_test")
            .body(Body::empty())
            .unwrap();
        router(h.state.clone()).oneshot(req)
    };
    let today = chrono::Utc::now().format("%Y-%m-%d");
    let day = format!("events/project=default/date={today}/broken.parquet");
    let broken = h.state.data_dir.join(day);
    std::fs::write(&broken, "not parquet").unwrap();
    let r = forget().await.unwrap();
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(!h.state.meta.is_forgotten("default", "u1").unwrap());
    std::fs::remove_file(&broken).unwrap();
    assert_eq!(forget().await.unwrap().status(), StatusCode::OK);
    assert!(h.state.meta.is_forgotten("default", "u1").unwrap());
}
