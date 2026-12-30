use super::*;

const DIR: &str = "/srv/private/openlens-data";

fn run(ok: bool) -> BackupRun {
    BackupRun {
        at: "2026-11-26T03:00:00Z".into(),
        ok,
        files: 12,
        bytes: 4096,
        secs: 1.5,
        dest: format!("{DIR}/backups/2026-11-26T0300"),
        s3: None,
        error: (!ok).then(|| format!("{DIR}/backups/x: no space left")),
        how: "schedule".into(),
    }
}

fn view() -> StorageView {
    StorageView {
        from_env: false,
        bucket: None,
        region: None,
        endpoint: None,
        prefix: None,
        access_key: None,
        secret_set: false,
        secret_ok: false,
        last_ok: None,
        last_objects: None,
        last_error: None,
        plan: BackupPlan {
            schedule: "weekly".into(),
            hour: 3,
            weekday: 2,
            keep: 14,
            dir: String::new(),
            folder: format!("{DIR}/backups"),
            to_s3: false,
        },
        history: vec![run(true)],
        running: false,
        has_latest: true,
        data_dir: DIR.into(),
        cold_on: false,
        cold_from_env: false,
        cold_blocked: None,
        cold_days: 0,
        capacity: Err("not now".into()),
        s3: crate::S3Holdings::default(),
        notice: None,
        error: None,
        open: None,
        errors: FormErrors::new(),
        confirm_move: false,
        tz: "UTC".into(),
    }
}

/// The view with a copy that works.
fn copied() -> StorageView {
    StorageView {
        bucket: Some("kept".into()),
        secret_set: true,
        secret_ok: true,
        last_ok: Some("2026-11-26T03:00:00Z".into()),
        ..view()
    }
}

fn page(v: &StorageView) -> String {
    let html = storage(v).into_string();
    assert!(!html.contains("/srv/private"), "a full path: {html}");
    html
}

#[test]
fn a_failed_backup_is_said_first_with_its_reason() {
    let mut v = view();
    assert!(!page(&v).contains("The last backup failed"));
    v.history = vec![run(false), run(true)];
    let html = page(&v);
    let said = html.find("The last backup failed").unwrap();
    assert!(said < html.find("id=\"backups\"").unwrap());
    assert!(html.contains("openlens-data/backups/x: no space left"));
    assert!(html.contains("The last good one:"));
}

#[test]
fn a_backup_under_way_disables_the_button_and_says_so() {
    let mut v = view();
    let button = |html: &str| {
        let from = html.find("/settings/storage/backups/run").unwrap();
        html[from..].split("</form>").next().unwrap().to_owned()
    };
    assert!(!button(&page(&v)).contains("disabled"));
    v.running = true;
    let html = page(&v);
    assert!(button(&html).contains("disabled") && html.contains("A backup is being made"));
}

#[test]
fn the_hours_are_said_in_utc_and_each_line_opens_alone() {
    let mut v = view();
    let html = page(&v);
    assert!(html.contains("Every Tuesday at 03:00 UTC"));
    assert!(html.contains("The last 14") && html.contains("Done"));
    assert!(!html.contains("<table"), "the runs are one click away");
    v.open = Some("when".into());
    let html = page(&v);
    assert!(html.contains("Hour, UTC") && !html.contains(r#"name="keep""#));
    v.open = Some("keep".into());
    let html = page(&v);
    for field in ["keep", "dir", "to_s3"] {
        assert!(html.contains(&format!("name=\"{field}\"")), "{field}");
    }
    v.open = Some("runs".into());
    let html = page(&v);
    assert!(html.contains("<table") && html.contains("latest.tar.gz"));
    assert!(html.contains("Bring a backup back"));
}

#[test]
fn old_days_move_only_after_a_copy_that_works() {
    let mut v = view();
    assert!(!page(&v).contains("confirm=move"));
    assert!(page(&v).contains("Needs a copy that works first"));
    v = copied();
    assert!(page(&v).contains("confirm=move"));
    v.last_error = Some("2026-11-27T03:00:00+00:00 refused".into());
    let html = page(&v);
    assert!(!html.contains("confirm=move"));
    assert!(html.contains("The last copy failed") && !html.contains("2026-11-27T03"));
    v = copied();
    v.confirm_move = true;
    let html = page(&v);
    assert!(html.contains("S3 becomes the only copy") && html.contains(r#"name="confirm""#));
    // On: off at once, and the number of days there stays.
    v = copied();
    v.cold_on = true;
    v.cold_days = 3;
    v.cold_blocked = Some("a rule expires objects".into());
    let html = page(&v);
    assert!(html.contains(r#"name="on" value="off""#), "{html}");
    assert!(html.contains("3 days of events are only on S3"));
    assert!(html.contains("No day moves: a rule expires objects"));
}

#[test]
fn what_the_environment_sets_has_no_button() {
    let mut v = copied();
    v.from_env = true;
    v.cold_from_env = true;
    v.open = Some("copy".into());
    let html = page(&v);
    assert!(html.contains("Set by the environment"));
    assert!(!html.contains(r#"name="bucket""#) && !html.contains("confirm=move"));
}
