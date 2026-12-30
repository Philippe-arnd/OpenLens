//! A form whose write fails says so, and nothing is audited as done.

use super::*;

/// A harness whose store reads as usual and refuses every write from the
/// moment [`refuse_writes`] is called.
fn on_disk() -> Harness {
    let mut h = harness();
    let meta = Meta::open(&h.state.data_dir.join("meta.db")).unwrap();
    h.key = meta.ensure_default_project(None).unwrap().api_key;
    h.state.meta = Arc::new(meta);
    h
}

/// Poison the writer's lock: writes fail, the readers go on.
fn refuse_writes(h: &Harness) {
    let meta = h.state.meta.clone();
    let died = std::thread::spawn(move || {
        let _ = meta.setting_or_init("never-set", || -> String { panic!("on purpose") });
    })
    .join();
    assert!(died.is_err());
    assert!(h.state.meta.set_setting("x", "y").is_err());
}

#[tokio::test]
async fn the_storage_page_says_when_nothing_was_saved() {
    let h = on_disk();
    let owner = login_cookie(&h).await;
    let save = "action=save&bucket=first&region=eu-west-1&access_key=AKID&secret=TopSecret123";
    let uri = "/settings/storage/s3";
    let (status, _) = post_form_body(&h, uri, &owner, save).await;
    assert_eq!(status, StatusCode::OK);
    // Old days move only once a copy was made.
    let made = chrono::Utc::now().to_rfc3339();
    h.state.meta.set_setting("s3:last_ok", &made).unwrap();
    refuse_writes(&h);

    for (uri, body) in [
        (uri, "action=save&bucket=second&access_key=AKID"),
        (uri, "action=remove"),
        ("/settings/storage/cold", "confirm=move"),
        (
            "/settings/storage/backups",
            "schedule=daily&hour=3&weekday=1&keep=2",
        ),
    ] {
        let (status, page) = post_form_body(&h, uri, &owner, body).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{uri} {body}");
        assert!(page.contains("Not saved"), "{uri} {body}");
        assert!(
            !page.contains("Backup plan saved") && !page.contains("destination removed"),
            "{uri} {body}"
        );
    }
    let bucket = h.state.meta.setting("s3:bucket").unwrap();
    assert_eq!(bucket.as_deref(), Some("first"));
}

#[tokio::test]
async fn a_flag_or_survey_still_there_is_not_shown_as_deleted() {
    let h = on_disk();
    let owner = login_cookie(&h).await;
    for (uri, body) in [
        ("/p/default/flags-edit", "key=editor&rollout=20"),
        (
            "/p/default/surveys-edit",
            "key=useful&question=How+useful%3F&kind=rating&trigger=saved&sample=10",
        ),
    ] {
        let status = post_form(&h, uri, &owner, body).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{uri}");
    }
    refuse_writes(&h);
    for (uri, body) in [
        ("/p/default/flags/editor/delete", "confirm=editor"),
        ("/p/default/surveys/useful/delete", "confirm=useful"),
    ] {
        let (status, page) = post_form_body(&h, uri, &owner, body).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{uri}");
        assert!(page.contains("still there"), "{uri}");
    }
    assert_eq!(h.state.meta.flags("default").unwrap().len(), 1);
    assert_eq!(h.state.meta.surveys("default").unwrap().len(), 1);
}

#[tokio::test]
async fn the_feedback_themes_and_the_github_token_report_a_failed_write() {
    let h = on_disk();
    let owner = login_cookie(&h).await;
    refuse_writes(&h);
    let (status, page) = post_form_body(&h, "/p/default/feedback/themes", &owner, "on=on").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(page.contains("Not saved"));
    assert!(openlens_engine::commands::Host::set_github_token(&*h.state, "ghp_test_1").is_err());
}
